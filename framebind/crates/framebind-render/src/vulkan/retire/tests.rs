use ash::vk::Handle;

use super::*;
use crate::alloc_count::heap_ops;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Event {
    Wait(u64),
    Reset(u64),
    WaitIdle,
    Destroy(u32),
    Leak(u32),
    DestroyFence(u64),
    Warn(&'static str),
    Release(u32),
    SignalSlot(usize),
    WaitSlot(usize),
}
use Event::*;

/// The device as scripted results: a fence is signalled when a test says so or after a wait
/// that returned, and a "stuck" fence never signals (its wait times out). Records every call
/// that reaches the device. A retired swapchain is a number.
#[derive(Default)]
struct Fake {
    events: Vec<Event>,
    signalled: Vec<u64>,
    stuck: Vec<u64>,
    lost: Vec<u64>,
    idle: Option<vk::Result>,
    release_fails: bool,
    signal_slot_fails: bool,
    /// There is no live swapchain to give an image back to.
    no_swapchain: bool,
}

impl Fake {
    fn signal(&mut self, fence: vk::Fence) {
        self.signalled.push(fence.as_raw());
    }

    fn stick(&mut self, fence: vk::Fence) {
        self.stuck.push(fence.as_raw());
    }

    fn destroyed(&self, retired: u32) -> bool {
        self.events.contains(&Destroy(retired))
    }

    fn count(&self, event: Event) -> usize {
        self.events.iter().filter(|e| **e == event).count()
    }

    fn position(&self, event: Event) -> usize {
        self.events
            .iter()
            .position(|e| *e == event)
            .unwrap_or_else(|| panic!("{event:?} was not recorded: {:?}", self.events))
    }
}

impl PresentFenceOps for Fake {
    type Retired = u32;

    fn is_signalled(&mut self, fence: vk::Fence) -> bool {
        self.signalled.contains(&fence.as_raw())
    }

    fn wait(&mut self, fence: vk::Fence) -> Result<(), vk::Result> {
        let raw = fence.as_raw();
        self.events.push(Wait(raw));
        if self.stuck.contains(&raw) {
            return Err(vk::Result::TIMEOUT);
        }
        if self.lost.contains(&raw) {
            return Err(vk::Result::ERROR_DEVICE_LOST);
        }
        self.signalled.push(raw);
        Ok(())
    }

    fn reset(&mut self, fence: vk::Fence) -> Result<(), vk::Result> {
        self.events.push(Reset(fence.as_raw()));
        self.signalled.retain(|&f| f != fence.as_raw());
        Ok(())
    }

    fn wait_idle(&mut self) -> Result<(), vk::Result> {
        self.events.push(WaitIdle);
        self.idle.map_or(Ok(()), Err)
    }

    unsafe fn destroy(&mut self, retired: u32) {
        self.events.push(Destroy(retired));
    }

    fn leak(&mut self, retired: u32) {
        self.events.push(Leak(retired));
    }

    unsafe fn destroy_fence(&mut self, fence: vk::Fence) {
        self.events.push(DestroyFence(fence.as_raw()));
    }

    fn warn(&mut self, kind: &'static str) {
        self.events.push(Warn(kind));
    }

    fn has_swapchain(&self) -> bool {
        !self.no_swapchain
    }

    fn release_image(&mut self, image: u32) -> Result<(), vk::Result> {
        self.events.push(Release(image));
        if self.release_fails {
            Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
        } else {
            Ok(())
        }
    }

    unsafe fn signal_slot_after_acquire(&mut self, frame: usize) -> Result<(), vk::Result> {
        self.events.push(SignalSlot(frame));
        if self.signal_slot_fails {
            Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
        } else {
            Ok(())
        }
    }

    fn wait_slot(&mut self, frame: usize) -> Result<(), vk::Result> {
        self.events.push(WaitSlot(frame));
        Ok(())
    }
}

fn pool(count: u64) -> PresentFences<u32> {
    let fences: Vec<vk::Fence> = (1..=count).map(vk::Fence::from_raw).collect();
    PresentFences::new(&fences)
}

/// One present on the live swapchain that returned `result`: takes a fence as the backend does
/// and records it.
fn present_returning(
    pf: &mut PresentFences<u32>,
    fake: &mut Fake,
    result: Result<bool, vk::Result>,
) -> Option<vk::Fence> {
    let fence = pf.take_for_present(fake);
    pf.presented(fence, result);
    fence
}

/// One present that went through.
fn present(pf: &mut PresentFences<u32>, fake: &mut Fake) -> Option<vk::Fence> {
    present_returning(pf, fake, Ok(false))
}

/// Retires the live swapchain as the retired number `id`.
fn retire(pf: &mut PresentFences<u32>, fake: &mut Fake, id: u32) {
    // SAFETY: the fake has no device; its idle wait, which the real caller makes, is the
    // caller's duty and needs nothing here, and every present of the swapchain went through
    // `present` above.
    unsafe { pf.retire(id, fake) };
}

/// A swapchain that presented once and was retired as `id`; its fence.
fn retire_after_one_present(pf: &mut PresentFences<u32>, fake: &mut Fake, id: u32) -> vk::Fence {
    let fence = present(pf, fake).expect("the pool has a fence");
    retire(pf, fake, id);
    fence
}

#[test]
fn a_retired_swapchain_waits_for_its_fences() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let first = present(&mut pf, &mut fake).expect("fence");
    let second = present(&mut pf, &mut fake).expect("fence");
    retire(&mut pf, &mut fake, 7);
    assert_eq!(pf.queued(), 1);
    assert!(!fake.destroyed(7), "no fence has signalled");
    // The next present polls the entry: one fence signalled is not enough.
    fake.signal(first);
    present(&mut pf, &mut fake);
    assert!(!fake.destroyed(7), "one fence of two signalled");
    fake.signal(second);
    present(&mut pf, &mut fake);
    assert!(fake.destroyed(7));
    assert!(fake.position(Wait(first.as_raw())) < fake.position(Destroy(7)));
    assert!(fake.position(Wait(second.as_raw())) < fake.position(Destroy(7)));
}

#[test]
fn signalled_fences_free_the_entry() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let fence = retire_after_one_present(&mut pf, &mut fake, 3);
    assert_eq!((pf.queued(), pf.free()), (1, 9));
    fake.signal(fence);
    // The poll frees the entry and its fence goes back to the pool, reset; this present takes
    // one of the ten.
    present(&mut pf, &mut fake);
    assert_eq!(pf.queued(), 0);
    assert_eq!(pf.free(), 9);
    assert!(fake.position(Reset(fence.as_raw())) < fake.position(Destroy(3)));
}

#[test]
fn a_reused_fence_never_frees_an_old_entry() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let old = retire_after_one_present(&mut pf, &mut fake, 1);
    // The new swapchain presents more often than a swapchain holds fences; every fence it uses
    // comes from the pool, never from the retired entry.
    for _ in 0..6 {
        let fresh = present(&mut pf, &mut fake).expect("a fence is free");
        assert_ne!(fresh, old);
    }
    assert!(!fake.destroyed(1), "the old fence never signalled");
    assert_eq!(fake.count(Wait(old.as_raw())), 0);
    assert_eq!(fake.count(Reset(old.as_raw())), 0);
}

#[test]
fn a_full_queue_waits_on_the_oldest() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let oldest = retire_after_one_present(&mut pf, &mut fake, 1);
    for id in 2..=MAX_RETIRED_SWAPCHAINS as u32 {
        retire_after_one_present(&mut pf, &mut fake, id);
    }
    assert_eq!(pf.queued(), MAX_RETIRED_SWAPCHAINS);
    assert!(
        fake.events.is_empty(),
        "nothing waited while there was room"
    );
    let newest = MAX_RETIRED_SWAPCHAINS as u32 + 1;
    retire_after_one_present(&mut pf, &mut fake, newest);
    assert_eq!(pf.queued(), MAX_RETIRED_SWAPCHAINS);
    assert!(fake.position(Wait(oldest.as_raw())) < fake.position(Destroy(1)));
    assert!(!fake.destroyed(2), "only the oldest is settled");
}

#[test]
fn a_timed_out_entry_is_leaked() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let stuck = present(&mut pf, &mut fake).expect("fence");
    fake.stick(stuck);
    retire(&mut pf, &mut fake, 1);
    for id in 2..=MAX_RETIRED_SWAPCHAINS as u32 + 1 {
        retire_after_one_present(&mut pf, &mut fake, id);
    }
    assert!(fake.events.contains(&Leak(1)));
    assert!(
        !fake.destroyed(1),
        "a swapchain a present may still use is not destroyed"
    );
    assert_eq!(fake.count(Warn(WARN_RETIRED_SWAPCHAIN_LEAK)), 1);
    assert_eq!(fake.count(Reset(stuck.as_raw())), 0);
    // The leaked swapchain also stops the backend's drop from destroying the device, and the
    // drop waits for no fence once it knows.
    let waits = fake.events.len();
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
    assert_eq!(fake.events.len(), waits);
}

#[test]
fn an_out_of_date_present_still_waits() {
    // A present that returns out-of-date with a fence attached keeps the fence: the entry
    // waits for it, and leaks on a timeout when it never signals.
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let fence = present(&mut pf, &mut fake).expect("fence");
    retire(&mut pf, &mut fake, 1);
    assert_eq!(pf.queued(), 1, "the fence keeps the entry waiting");
    fake.stick(fence);
    for id in 2..=MAX_RETIRED_SWAPCHAINS as u32 + 1 {
        retire_after_one_present(&mut pf, &mut fake, id);
    }
    assert!(fake.position(Wait(fence.as_raw())) < fake.position(Leak(1)));
}

#[test]
fn without_fences_the_device_wait_stays() {
    // The pool is empty, so the swapchain presents without a fence and retires on the device
    // wait: the wait comes before the destroy, and the entry is not queued.
    let (mut pf, mut fake) = (pool(0), Fake::default());
    assert_eq!(present(&mut pf, &mut fake), None);
    retire(&mut pf, &mut fake, 4);
    assert_eq!(pf.queued(), 0);
    assert!(fake.position(WaitIdle) < fake.position(Destroy(4)));
    // A device wait that fails for another reason than a lost device leaks it.
    let (mut pf, mut fake) = (pool(0), Fake::default());
    fake.idle = Some(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
    present(&mut pf, &mut fake);
    retire(&mut pf, &mut fake, 5);
    assert!(fake.events.contains(&Leak(5)));
    assert!(!fake.destroyed(5));
}

#[test]
fn an_unpresented_image_is_released_before_destroy() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    // SAFETY: the fake has no device; the image was acquired and never presented.
    unsafe { release_unpresented(&mut fake, 1, 2) }.expect("the fake succeeds");
    // The swapchain presented nothing, so it is destroyed at once, after the release.
    retire(&mut pf, &mut fake, 7);
    assert!(fake.position(Release(2)) < fake.position(Destroy(7)));
}

#[test]
fn a_released_image_waits_on_its_semaphore() {
    let mut fake = Fake::default();
    // SAFETY: as above.
    unsafe { release_unpresented(&mut fake, 1, 2) }.expect("the fake succeeds");
    // The semaphore is consumed and waited for before the image goes back: the release does
    // not promise that the acquire's pending signal survives it.
    assert_eq!(fake.events, [SignalSlot(1), WaitSlot(1), Release(2)]);
    // A release that fails returns its error after the semaphore was consumed.
    let mut fake = Fake {
        release_fails: true,
        ..Fake::default()
    };
    // SAFETY: as above.
    let result = unsafe { release_unpresented(&mut fake, 0, 1) };
    assert_eq!(result, Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
    assert_eq!(fake.events, [SignalSlot(0), WaitSlot(0), Release(1)]);
    // A batch that was not submitted has nothing to wait for, and the image still goes back.
    let mut fake = Fake {
        signal_slot_fails: true,
        ..Fake::default()
    };
    // SAFETY: as above.
    assert!(unsafe { release_unpresented(&mut fake, 0, 1) }.is_err());
    assert_eq!(fake.events, [SignalSlot(0), Release(1)]);
}

#[test]
fn a_missing_swapchain_still_consumes_the_semaphore() {
    let mut fake = Fake {
        no_swapchain: true,
        ..Fake::default()
    };
    // SAFETY: the fake has no device; the image was acquired and never presented.
    let result = unsafe { release_unpresented(&mut fake, 1, 2) };
    // The batch and its wait run, the release does not, and the failure is reported.
    assert_eq!(result, Err(vk::Result::ERROR_OUT_OF_DATE_KHR));
    assert_eq!(fake.events, [SignalSlot(1), WaitSlot(1)]);
}

#[test]
fn drop_waits_for_every_entry_first() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let first = retire_after_one_present(&mut pf, &mut fake, 1);
    let second = retire_after_one_present(&mut pf, &mut fake, 2);
    let live = present(&mut pf, &mut fake).expect("fence");
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Destroy);
    assert!(!fake.events.iter().any(|e| matches!(e, Destroy(_))));
    for fence in [first, second, live] {
        assert_eq!(fake.count(Wait(fence.as_raw())), 1);
    }
    // SAFETY: the fake's waits returned `Ok`.
    unsafe { pf.destroy_all(&mut fake) };
    let last_wait = fake.position(Wait(live.as_raw()));
    assert!(fake.position(Destroy(1)) > last_wait);
    assert!(fake.position(Destroy(2)) > last_wait);
    for fence in 1..=10 {
        assert_eq!(fake.count(DestroyFence(fence)), 1, "fence {fence}");
    }
}

#[test]
fn a_stuck_fence_makes_the_drop_leak() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let stuck = retire_after_one_present(&mut pf, &mut fake, 1);
    let later = retire_after_one_present(&mut pf, &mut fake, 2);
    fake.stick(stuck);
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
    assert!(!fake.events.iter().any(|e| matches!(e, Destroy(_))));
    // The drop runs on the UI thread: it stops at the first fence that did not signal.
    assert_eq!(fake.count(Wait(later.as_raw())), 0);
}

#[test]
fn a_lost_device_lets_an_entry_go() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let lost = retire_after_one_present(&mut pf, &mut fake, 1);
    fake.lost.push(lost.as_raw());
    for id in 2..=MAX_RETIRED_SWAPCHAINS as u32 + 1 {
        retire_after_one_present(&mut pf, &mut fake, id);
    }
    assert!(fake.destroyed(1));
    assert_eq!(fake.count(Warn(WARN_RETIRED_SWAPCHAIN_LEAK)), 0);
    // The lost device's fence cannot go back to the pool: it is destroyed.
    assert_eq!(fake.count(DestroyFence(lost.as_raw())), 1);
}

#[test]
fn an_empty_pool_takes_the_device_wait() {
    // One fence: the swapchain's first present takes it, its second finds the pool empty.
    let (mut pf, mut fake) = (pool(1), Fake::default());
    let only = present(&mut pf, &mut fake).expect("the one fence");
    assert_eq!(present(&mut pf, &mut fake), None);
    assert_eq!(present(&mut pf, &mut fake), None);
    // Counted once for the swapchain, not once for each present.
    assert_eq!(fake.count(Warn(WARN_PRESENT_FENCES_EMPTY)), 1);
    retire(&mut pf, &mut fake, 8);
    // The entry waits for the fence it has and for the device.
    assert!(fake.position(Wait(only.as_raw())) < fake.position(WaitIdle));
    assert!(fake.position(WaitIdle) < fake.position(Destroy(8)));
    // The fence is back in the pool, reset, for the next swapchain; the flag is gone with it.
    assert_eq!(pf.free(), 1);
    assert!(present(&mut pf, &mut fake).is_some());
    assert_eq!(fake.count(Warn(WARN_PRESENT_FENCES_EMPTY)), 1);
}

#[test]
fn a_swapchain_holds_at_most_two_unsignalled_fences() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    for _ in 0..20 {
        let fence = present(&mut pf, &mut fake);
        assert!(fence.is_some(), "an old fence is waited for, then reused");
        assert!(pf.live() <= FRAMES_IN_FLIGHT as usize);
        // No fence is lost: each is in the pool or on the swapchain.
        assert_eq!(pf.free() + pf.live(), MAX_PRESENT_FENCES);
    }
    // A fence that never signals is waited for once; no third fence is taken meanwhile, and the
    // frames after it do not wait again.
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let stuck = present(&mut pf, &mut fake).expect("fence");
    fake.stick(stuck);
    present(&mut pf, &mut fake);
    for _ in 0..10 {
        assert_eq!(present(&mut pf, &mut fake), None);
    }
    assert_eq!(pf.live(), FRAMES_IN_FLIGHT as usize);
    assert_eq!(fake.count(Warn(WARN_PRESENT_FENCES_EMPTY)), 1);
    assert_eq!(fake.count(Wait(stuck.as_raw())), 1);
    // When it signals after all, the swapchain takes fences again.
    fake.signal(stuck);
    assert!(present(&mut pf, &mut fake).is_some());
}

#[test]
fn a_failed_enqueue_gives_the_fence_back() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    // The call failed to enqueue: its fence was never submitted, so it is free again at once.
    for error in [
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
    ] {
        present_returning(&mut pf, &mut fake, Err(error));
        assert_eq!((pf.live(), pf.free()), (0, MAX_PRESENT_FENCES), "{error:?}");
    }
    // The swapchain holds nothing, so it is destroyed at once, with no wait.
    retire(&mut pf, &mut fake, 1);
    assert_eq!(fake.events, [Destroy(1)]);
}

#[test]
fn other_failed_presents_keep_their_fence() {
    // The request counts as enqueued, or the state is not promised intact: the fence stays.
    for error in [
        vk::Result::ERROR_OUT_OF_DATE_KHR,
        vk::Result::ERROR_SURFACE_LOST_KHR,
        vk::Result::ERROR_FULL_SCREEN_EXCLUSIVE_MODE_LOST_EXT,
        vk::Result::ERROR_DEVICE_LOST,
    ] {
        let (mut pf, mut fake) = (pool(10), Fake::default());
        present_returning(&mut pf, &mut fake, Err(error));
        assert_eq!(pf.live(), 1, "{error:?}");
    }
    let (mut pf, mut fake) = (pool(10), Fake::default());
    present_returning(&mut pf, &mut fake, Ok(true));
    assert_eq!(pf.live(), 1, "a suboptimal present went through");
}

#[test]
fn a_timed_out_entry_waits_once() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let first = present(&mut pf, &mut fake).expect("fence");
    let second = present(&mut pf, &mut fake).expect("fence");
    fake.stick(first);
    fake.stick(second);
    retire(&mut pf, &mut fake, 1);
    for id in 2..=MAX_RETIRED_SWAPCHAINS as u32 + 1 {
        retire_after_one_present(&mut pf, &mut fake, id);
    }
    assert!(fake.events.contains(&Leak(1)));
    assert_eq!(fake.count(Wait(first.as_raw())), 1);
    // The first wait timed out: no second wait of up to a second for the entry's other fence.
    assert_eq!(fake.count(Wait(second.as_raw())), 0);
}

#[test]
fn an_overflowing_list_takes_the_device_wait() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    // A third fence on a swapchain that holds two is not kept; it may be pending, so the
    // swapchain is replaced on the device wait and the device is never destroyed under it.
    for raw in 11..=13 {
        pf.presented(Some(vk::Fence::from_raw(raw)), Ok(false));
    }
    assert_eq!(pf.live(), FRAMES_IN_FLIGHT as usize);
    retire(&mut pf, &mut fake, 1);
    assert!(fake.position(WaitIdle) < fake.position(Destroy(1)));
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
}

#[test]
fn a_full_pool_makes_the_drop_leak() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    // A fence the pool has no room for is not tracked any more: the device is not destroyed.
    let stray = vk::Fence::from_raw(99);
    pf.presented(Some(stray), Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
    assert_eq!(pf.free(), MAX_PRESENT_FENCES);
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
}

#[test]
fn the_fence_path_allocates_nothing() {
    // Every vector the fake pushes to has room, so only the code under test could allocate.
    let mut fake = Fake {
        events: Vec::with_capacity(8192),
        signalled: Vec::with_capacity(8192),
        stuck: Vec::with_capacity(16),
        ..Fake::default()
    };
    let mut pf = pool(10);
    // Warm-up: the first fenceless present of a swapchain counts its warning, which allocates
    // in the real log, once.
    present(&mut pf, &mut fake);
    retire(&mut pf, &mut fake, 0);
    let spent = heap_ops(|| {
        // Steady presents, each swapchain retired into a queue that fills and settles.
        for id in 1..40 {
            for _ in 0..6 {
                present(&mut pf, &mut fake);
            }
            retire(&mut pf, &mut fake, id);
        }
        // A stuck fence: the one wait, the fenceless presents, the device wait, and a leak.
        for id in 40..46 {
            // Each leaked entry keeps its fences, so the pool runs low: the swapchains after
            // the first few go without a fence.
            if let Some(stuck) = present(&mut pf, &mut fake) {
                fake.stick(stuck);
            }
            for _ in 0..4 {
                present(&mut pf, &mut fake);
            }
            retire(&mut pf, &mut fake, id);
        }
        // A present that failed to enqueue gives its fence back.
        present_returning(
            &mut pf,
            &mut fake,
            Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY),
        );
    });
    assert_eq!(spent, 0, "heap operations on the fence path");
}

#[test]
fn the_pool_holds_the_bound() {
    assert_eq!(MAX_PRESENT_FENCES, 10);
    assert_eq!(MAX_RETIRED_SWAPCHAINS, 4);
    // More fences than the bound are not kept.
    assert_eq!(pool(25).free(), MAX_PRESENT_FENCES);
}
