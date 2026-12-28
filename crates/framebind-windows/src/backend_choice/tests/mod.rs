use std::cell::RefCell;
#[cfg(not(target_os = "windows"))]
use std::num::NonZero;
use std::rc::Rc;

use framebind_host::driver::BackendChoice;
use framebind_host::lab_property::merge;
use framebind_host::testing::{lines, recording_log};
use framebind_render::backend::RenderError;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use super::*;
#[cfg(not(target_os = "windows"))]
use crate::surface::Win32Surface;

#[cfg(target_os = "windows")]
mod machine;

const D3D: BackendChoice = BackendChoice::Direct3D11;
const VULKAN: BackendChoice = BackendChoice::Vulkan;
const WARP: BackendChoice = BackendChoice::Warp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Make(BackendChoice),
    Drop(BackendChoice),
}

type Steps = Rc<RefCell<Vec<Step>>>;

struct Fake {
    choice: BackendChoice,
    steps: Steps,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.steps.borrow_mut().push(Step::Drop(self.choice));
    }
}

/// Records each make. Only the backends in `starts` start, and the others are refused.
fn maker(
    steps: &Steps,
    starts: &'static [BackendChoice],
    refusal: fn() -> Refusal,
) -> impl FnMut(BackendChoice) -> Result<Fake, Refusal> {
    let steps = Rc::clone(steps);
    move |choice| {
        steps.borrow_mut().push(Step::Make(choice));
        if starts.contains(&choice) {
            Ok(Fake {
                choice,
                steps: Rc::clone(&steps),
            })
        } else {
            Err(refusal())
        }
    }
}

fn unsupported() -> Refusal {
    Refusal::Render(RenderError::Unsupported("test"))
}

fn order_of(config: RendererConfig, value: &[u8]) -> StartOrder {
    StartOrder::new(config.backend_preference(), merge(config, value).backend)
}

/// The backends that `order` tries when none starts.
fn tried(order: &mut StartOrder) -> Vec<BackendChoice> {
    let steps = Steps::default();
    let (_, log) = recording_log();
    let started = order.start(maker(&steps, &[], unsupported), &log);
    assert!(started.is_err(), "nothing starts");
    let made = |step: &Step| match *step {
        Step::Make(choice) => Some(choice),
        Step::Drop(_) => None,
    };
    steps.borrow().iter().filter_map(made).collect()
}

#[test]
fn the_default_order_is_d3d_vulkan_warp() {
    let order = |preference| tried(&mut StartOrder::new(preference, None));
    assert_eq!(order(BackendPreference::Default), [D3D, VULKAN, WARP]);
    assert_eq!(order(BackendPreference::Direct3D), [D3D, VULKAN, WARP]);
    let config = RendererConfig::new();
    assert_eq!(tried(&mut order_of(config, b"")), [D3D, VULKAN, WARP]);
}

#[test]
fn a_vulkan_preference_tries_vulkan_first() {
    let order = StartOrder::new(BackendPreference::Vulkan, None);
    assert_eq!(tried(&mut order.clone()), [VULKAN, D3D, WARP]);
    let config = RendererConfig::new().with_backend_preference(BackendPreference::Vulkan);
    assert_eq!(tried(&mut order_of(config, b"")), [VULKAN, D3D, WARP]);
}

#[test]
fn the_lab_key_overrides_the_app() {
    let app = RendererConfig::new().with_backend_preference(BackendPreference::Vulkan);
    let lab = app.with_lab_override(true);
    // A measuring run draws with the backend the lab names and never with another.
    for (value, only) in [
        (&b"backend=d3d11"[..], D3D),
        (b"backend=vulkan", VULKAN),
        (b"backend=warp", WARP),
    ] {
        assert_eq!(tried(&mut order_of(lab, value)), [only], "{value:?}");
    }
    // An unknown value is ignored.
    assert_eq!(
        tried(&mut order_of(lab, b"backend=metal")),
        [VULKAN, D3D, WARP]
    );
    // Without the lab override the value is not read.
    assert_eq!(
        tried(&mut order_of(app, b"backend=warp")),
        [VULKAN, D3D, WARP]
    );
}

#[test]
fn each_fallback_is_logged_with_its_reason() {
    let steps = Steps::default();
    let (recorded, log) = recording_log();
    let mut order = StartOrder::new(BackendPreference::Default, None);
    let started = order
        .start(maker(&steps, &[WARP], || Refusal::NotBuilt), &log)
        .unwrap_or_else(|refusal| panic!("WARP starts: {}", refusal.kind()));
    assert_eq!(started.choice, WARP);
    assert_eq!(
        lines(&recorded),
        [
            "render_fallback=Direct3D11 reason=NotBuilt",
            "render_fallback=Vulkan reason=NotBuilt",
            "render_backend=Warp",
        ]
    );
}

#[test]
fn a_fake_loader_refusal_falls_back_to_d3d() {
    let steps = Steps::default();
    let (recorded, log) = recording_log();
    let mut order = StartOrder::new(BackendPreference::Vulkan, None);
    // What `VulkanBackend::new` answers on a machine without `vulkan-1.dll`.
    let no_loader = || Refusal::Render(RenderError::Unsupported("vulkan loader"));
    let started = order
        .start(maker(&steps, &[D3D], no_loader), &log)
        .unwrap_or_else(|refusal| panic!("Direct3D starts: {}", refusal.kind()));
    assert_eq!(started.choice, D3D);
    assert_eq!(
        lines(&recorded),
        [
            "render_fallback=Vulkan reason=Unsupported",
            "render_backend=Direct3D11"
        ]
    );
}

#[test]
fn the_last_refusal_is_returned_not_logged() {
    let steps = Steps::default();
    let (recorded, log) = recording_log();
    let mut order = StartOrder::new(BackendPreference::Default, None);
    let refused = order.start(maker(&steps, &[], || Refusal::NotBuilt), &log);
    let Err(refusal) = refused else {
        panic!("nothing starts")
    };
    assert_eq!(refusal.kind(), "NotBuilt");
    // The third refusal has no fallback, so the caller logs it.
    assert_eq!(
        lines(&recorded),
        [
            "render_fallback=Direct3D11 reason=NotBuilt",
            "render_fallback=Vulkan reason=NotBuilt",
        ]
    );
    // The order is used up.
    let again = order.start(maker(&steps, &[D3D, VULKAN, WARP], unsupported), &log);
    assert_eq!(again.map(|_| ()).map_err(|r| r.kind()), Err("NoneLeft"));
    assert_eq!(steps.borrow().len(), 3, "no make after the last");
}

#[test]
fn a_given_up_backend_drops_before_the_next() {
    let steps = Steps::default();
    let (recorded, log) = recording_log();
    let mut order = StartOrder::new(BackendPreference::Default, None);
    let mut make = maker(&steps, &[D3D, VULKAN], unsupported);
    let first = order
        .start(&mut make, &log)
        .unwrap_or_else(|refusal| panic!("D3D starts: {}", refusal.kind()));
    // A window takes one swap chain at a time, so this one has to go before the next is made.
    let refusal = Refusal::Render(RenderError::Device(-4));
    let next = order
        .fall_back(first, refusal, &mut make, &log)
        .unwrap_or_else(|refusal| panic!("Vulkan starts: {}", refusal.kind()));
    assert_eq!(next.choice, VULKAN);
    assert_eq!(
        *steps.borrow(),
        [Step::Make(D3D), Step::Drop(D3D), Step::Make(VULKAN)]
    );
    assert_eq!(
        lines(&recorded),
        [
            "render_backend=Direct3D11",
            "render_fallback=Direct3D11 reason=Device",
            "render_backend=Vulkan",
        ]
    );
}

#[test]
fn a_fall_back_from_the_last_returns_its_refusal() {
    let steps = Steps::default();
    let (recorded, log) = recording_log();
    let mut order = StartOrder::new(BackendPreference::Default, Some(VULKAN));
    let mut make = maker(&steps, &[VULKAN], unsupported);
    let only = order
        .start(&mut make, &log)
        .unwrap_or_else(|refusal| panic!("Vulkan starts: {}", refusal.kind()));
    let refused = order.fall_back(
        only,
        Refusal::Render(RenderError::SurfaceLost),
        &mut make,
        &log,
    );
    assert_eq!(
        refused.map(|_| ()).map_err(|r| r.kind()),
        Err("SurfaceLost")
    );
    // Dropped, and no other one made.
    assert_eq!(*steps.borrow(), [Step::Make(VULKAN), Step::Drop(VULKAN)]);
    assert_eq!(lines(&recorded), ["render_backend=Vulkan"]);
}

#[test]
fn each_render_error_has_a_fixed_kind() {
    let kind = |error| Refusal::Render(error).kind();
    assert_eq!(kind(RenderError::Unsupported("vulkan 1.1")), "Unsupported");
    assert_eq!(kind(RenderError::SurfaceLost), "SurfaceLost");
    assert_eq!(kind(RenderError::OutOfDate), "OutOfDate");
    assert_eq!(kind(RenderError::Device(-3)), "Device");
    assert_eq!(Refusal::NotBuilt.kind(), "NotBuilt");
    assert_eq!(Refusal::NoneLeft.kind(), "NoneLeft");
}

/// The handles name no window, since no test here reaches `create`.
#[cfg(not(target_os = "windows"))]
#[expect(
    unsafe_code,
    reason = "a surface over made-up handles, for answers that never use them"
)]
fn surface() -> Win32Surface {
    let handle = NonZero::new(1).expect("1 is not 0");
    // SAFETY: the contract of `Win32Surface::new` starts at the first `create` or `d3d_backend`
    // call, which no test here makes.
    unsafe { Win32Surface::new(handle, handle) }
}

#[cfg(not(target_os = "windows"))]
#[test]
fn direct3d_and_warp_are_not_built_off_windows() {
    let size = Size { w: 64, h: 64 };
    let config = RendererConfig::new();
    for choice in [D3D, WARP] {
        let made = make_backend(choice, &surface(), size, &config, &|_| {});
        assert_eq!(made.map(|_| ()).map_err(|r| r.kind()), Err("NotBuilt"));
    }
}
