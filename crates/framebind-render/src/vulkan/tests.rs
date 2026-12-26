use super::*;

#[test]
fn no_swapchain_asks_for_present_scaling() {
    let source = include_str!("swapchain.rs");
    let create_info = concat!("Swapchain", "PresentScaling");
    assert!(
        !source.contains(create_info),
        "the Linux host owns the Wayland surface's viewport"
    );
    assert!(
        !source.contains(concat!("push", "_next")),
        "nothing is chained onto the swapchain's create info"
    );
}

#[test]
fn vulkan_errors_map_to_render_errors() {
    assert!(matches!(
        vk_err(vk::Result::ERROR_SURFACE_LOST_KHR),
        RenderError::SurfaceLost
    ));
    assert!(matches!(
        vk_err(vk::Result::ERROR_OUT_OF_DATE_KHR),
        RenderError::OutOfDate
    ));
    assert!(matches!(
        vk_err(vk::Result::ERROR_DEVICE_LOST),
        RenderError::Device(-4)
    ));
}

#[test]
fn backend_can_move_to_the_render_thread() {
    fn assert_send<T: Send>() {}
    assert_send::<VulkanBackend>();
}

/// A surface that answers only what the trait asks; `create` is never called here.
struct NoWindow;

// SAFETY: `create` returns no surface, so it makes none of another instance or window.
unsafe impl PlatformSurface for NoWindow {
    fn instance_extensions(&self) -> &'static [&'static std::ffi::CStr] {
        &[]
    }

    unsafe fn create(
        &self,
        _entry: &ash::Entry,
        _instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        Err(vk::Result::ERROR_INITIALIZATION_FAILED)
    }
}

#[test]
fn the_default_region_origin_is_top_left() {
    assert_eq!(NoWindow.region_origin(), RegionOrigin::TopLeft);
    assert_eq!(RegionOrigin::default(), RegionOrigin::TopLeft);
}

#[test]
fn an_idle_wait_that_succeeded_or_lost_the_device_lets_the_drop_destroy() {
    // A lost device counts no resource as in use: the specification treats
    // `ERROR_DEVICE_LOST` as `SUCCESS` for that question.
    assert_eq!(teardown_after(Ok(())), Teardown::Destroy);
    assert_eq!(
        teardown_after(Err(vk::Result::ERROR_DEVICE_LOST)),
        Teardown::Destroy
    );
}

/// The backend's drop as scripted results: what the present fences and the atlas clear return,
/// and which calls were made, in order.
struct FakeDrop {
    fences: Teardown,
    clear: Result<(), vk::Result>,
    calls: Vec<&'static str>,
}

impl FakeDrop {
    fn new(fences: Teardown, clear: Result<(), vk::Result>) -> Self {
        Self {
            fences,
            clear,
            calls: Vec::new(),
        }
    }
}

impl DropOps for FakeDrop {
    fn wait_for_present_fences(&mut self) -> Teardown {
        self.calls.push("fences");
        self.fences
    }

    unsafe fn clear_atlases(&mut self) -> Result<(), vk::Result> {
        self.calls.push("clear");
        self.clear
    }
}

/// The steps `drop_steps` returns for an idle wait and a fake, with the calls it made.
fn plan(idle: Result<(), vk::Result>, fake: &mut FakeDrop) -> Vec<DropStep> {
    // SAFETY: `idle` is the scripted result of the fake's idle wait, which has no device.
    let steps = unsafe { drop_steps(idle, fake) };
    steps.into_iter().flatten().collect()
}

#[test]
fn the_atlases_clear_after_every_successful_idle_wait() {
    use DropStep::*;
    // The present fences signalled: the fences, then the clear, then the destroy.
    let mut fake = FakeDrop::new(Teardown::Destroy, Ok(()));
    assert_eq!(plan(Ok(()), &mut fake), [DestroyAll]);
    assert_eq!(fake.calls, ["fences", "clear"]);
    // A present fence did not signal: the objects are leaked, but the device is idle, so the
    // atlases are cleared and the mappings wiped first.
    let mut fake = FakeDrop::new(Teardown::Leak, Ok(()));
    assert_eq!(plan(Ok(()), &mut fake), [WipeRingAndStaging, Leak]);
    assert_eq!(fake.calls, ["fences", "clear"]);
}

#[test]
fn a_lost_device_clears_no_atlas() {
    use DropStep::*;
    let lost = Err(vk::Result::ERROR_DEVICE_LOST);
    let mut fake = FakeDrop::new(Teardown::Destroy, Ok(()));
    assert_eq!(plan(lost, &mut fake), [DestroyAll]);
    assert_eq!(fake.calls, ["fences"]);
    let mut fake = FakeDrop::new(Teardown::Leak, Ok(()));
    assert_eq!(plan(lost, &mut fake), [WipeRingAndStaging, Leak]);
    assert_eq!(fake.calls, ["fences"]);
}

#[test]
fn a_failed_idle_wait_skips_the_fence_wait() {
    let mut fake = FakeDrop::new(Teardown::Destroy, Ok(()));
    let steps = plan(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY), &mut fake);
    assert_eq!(steps, [DropStep::Leak]);
    // A submission may still run: no fence wait, no clear.
    assert!(fake.calls.is_empty(), "{:?}", fake.calls);
}

#[test]
fn the_drop_plan_allocates_nothing() {
    let mut fake = FakeDrop::new(Teardown::Leak, Ok(()));
    fake.calls = Vec::with_capacity(8);
    let ops = crate::alloc_count::heap_ops(|| {
        // SAFETY: the idle result is scripted; the fake has no device.
        let steps = unsafe { drop_steps(Ok(()), &mut fake) };
        assert_eq!(steps.into_iter().flatten().count(), 2);
    });
    assert_eq!(ops, 0, "heap operations while the drop plans its steps");
}

#[test]
fn a_failed_atlas_clear_never_destroys() {
    use DropStep::*;
    // The clear's own idle wait failed: it may still use the atlases, so the drop leaks. The
    // ring and staging, which it does not read, are still wiped.
    for error in [
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        vk::Result::ERROR_UNKNOWN,
    ] {
        let mut fake = FakeDrop::new(Teardown::Destroy, Err(error));
        assert_eq!(
            plan(Ok(()), &mut fake),
            [WipeRingAndStaging, Leak],
            "{error:?}"
        );
    }
    // A lost device during the clear counts no resource as in use.
    let mut fake = FakeDrop::new(Teardown::Destroy, Err(vk::Result::ERROR_DEVICE_LOST));
    assert_eq!(plan(Ok(()), &mut fake), [DestroyAll]);
}

#[test]
fn any_other_failed_idle_wait_makes_the_drop_leak() {
    // A submission may still run after these: nothing may be wiped or destroyed under it.
    for error in [
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        vk::Result::ERROR_UNKNOWN,
        vk::Result::ERROR_VALIDATION_FAILED_EXT,
    ] {
        assert_eq!(teardown_after(Err(error)), Teardown::Leak, "{error:?}");
    }
}
