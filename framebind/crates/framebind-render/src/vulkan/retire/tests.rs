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

/// A device that answers as the test says and records the calls. A fence signals when the test says
/// so or when it is waited for, unless it is stuck. A retired swapchain is a number.
#[derive(Default)]
struct Fake {
    events: Vec<Event>,
    signalled: Vec<u64>,
    stuck: Vec<u64>,
    lost: Vec<u64>,
    idle: Option<vk::Result>,
    release_fails: bool,
    signal_slot_fails: bool,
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

/// A present of the live swapchain that returned `result`.
fn present_returning(
    pf: &mut PresentFences<u32>,
    fake: &mut Fake,
    result: Result<bool, vk::Result>,
) -> Option<vk::Fence> {
    let fence = pf.take_for_present(fake);
    pf.presented(fence, result);
    fence
}

fn present(pf: &mut PresentFences<u32>, fake: &mut Fake) -> Option<vk::Fence> {
    present_returning(pf, fake, Ok(false))
}

fn retire(pf: &mut PresentFences<u32>, fake: &mut Fake, id: u32) {
    // SAFETY: the fake has no device, and every present went through `present`.
    unsafe { pf.retire(id, fake) };
}

/// Returns the fence of the present.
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
    present(&mut pf, &mut fake);
    assert_eq!(pf.queued(), 0);
    assert_eq!(pf.free(), 9);
    assert!(fake.position(Reset(fence.as_raw())) < fake.position(Destroy(3)));
}

#[test]
fn a_reused_fence_never_frees_an_old_entry() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    let old = retire_after_one_present(&mut pf, &mut fake, 1);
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
    let waits = fake.events.len();
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
    assert_eq!(fake.events.len(), waits);
}

#[test]
fn an_out_of_date_present_still_waits() {
    // An out-of-date present keeps its fence, which may never signal.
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
    // The pool is empty, so the present has no fence and the swapchain needs a device wait.
    let (mut pf, mut fake) = (pool(0), Fake::default());
    assert_eq!(present(&mut pf, &mut fake), None);
    retire(&mut pf, &mut fake, 4);
    assert_eq!(pf.queued(), 0);
    assert!(fake.position(WaitIdle) < fake.position(Destroy(4)));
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
    // SAFETY: the fake has no device.
    unsafe { release_unpresented(&mut fake, 1, 2) }.expect("the fake succeeds");
    retire(&mut pf, &mut fake, 7);
    assert!(fake.position(Release(2)) < fake.position(Destroy(7)));
}

#[test]
fn a_released_image_waits_on_its_semaphore() {
    let mut fake = Fake::default();
    // SAFETY: as above.
    unsafe { release_unpresented(&mut fake, 1, 2) }.expect("the fake succeeds");
    // The specification does not promise that the acquire's pending signal survives the release.
    assert_eq!(fake.events, [SignalSlot(1), WaitSlot(1), Release(2)]);
    let mut fake = Fake {
        release_fails: true,
        ..Fake::default()
    };
    // SAFETY: as above.
    let result = unsafe { release_unpresented(&mut fake, 0, 1) };
    assert_eq!(result, Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
    assert_eq!(fake.events, [SignalSlot(0), WaitSlot(0), Release(1)]);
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
    // SAFETY: the fake has no device.
    let result = unsafe { release_unpresented(&mut fake, 1, 2) };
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
    // The drop runs on the UI thread, so it must not wait for one stuck fence after the other.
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
    // It cannot go back to the pool.
    assert_eq!(fake.count(DestroyFence(lost.as_raw())), 1);
}

#[test]
fn an_empty_pool_takes_the_device_wait() {
    let (mut pf, mut fake) = (pool(1), Fake::default());
    let only = present(&mut pf, &mut fake).expect("the one fence");
    assert_eq!(present(&mut pf, &mut fake), None);
    assert_eq!(present(&mut pf, &mut fake), None);
    assert_eq!(fake.count(Warn(WARN_PRESENT_FENCES_EMPTY)), 1);
    retire(&mut pf, &mut fake, 8);
    assert!(fake.position(Wait(only.as_raw())) < fake.position(WaitIdle));
    assert!(fake.position(WaitIdle) < fake.position(Destroy(8)));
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
        assert_eq!(pf.free() + pf.live(), MAX_PRESENT_FENCES);
    }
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
    fake.signal(stuck);
    assert!(present(&mut pf, &mut fake).is_some());
}

#[test]
fn a_failed_enqueue_gives_the_fence_back() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    for error in [
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
    ] {
        present_returning(&mut pf, &mut fake, Err(error));
        assert_eq!((pf.live(), pf.free()), (0, MAX_PRESENT_FENCES), "{error:?}");
    }
    retire(&mut pf, &mut fake, 1);
    assert_eq!(fake.events, [Destroy(1)]);
}

#[test]
fn other_failed_presents_keep_their_fence() {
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
    assert_eq!(fake.count(Wait(second.as_raw())), 0);
}

#[test]
fn an_overflowing_list_takes_the_device_wait() {
    let (mut pf, mut fake) = (pool(10), Fake::default());
    // A swapchain holds two fences. The third may be pending.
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
    let stray = vk::Fence::from_raw(99);
    pf.presented(Some(stray), Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
    assert_eq!(pf.free(), MAX_PRESENT_FENCES);
    assert_eq!(pf.wait_for_all(&mut fake), Teardown::Leak);
}

#[test]
fn the_fence_path_allocates_nothing() {
    // Room for every event, so that only the code under test could allocate.
    let mut fake = Fake {
        events: Vec::with_capacity(8192),
        signalled: Vec::with_capacity(8192),
        stuck: Vec::with_capacity(16),
        ..Fake::default()
    };
    let mut pf = pool(10);
    // The first warning allocates in the log.
    present(&mut pf, &mut fake);
    retire(&mut pf, &mut fake, 0);
    let spent = heap_ops(|| {
        for id in 1..40 {
            for _ in 0..6 {
                present(&mut pf, &mut fake);
            }
            retire(&mut pf, &mut fake, id);
        }
        for id in 40..46 {
            // A leaked swapchain keeps its fences, so later ones find the pool empty.
            if let Some(stuck) = present(&mut pf, &mut fake) {
                fake.stick(stuck);
            }
            for _ in 0..4 {
                present(&mut pf, &mut fake);
            }
            retire(&mut pf, &mut fake, id);
        }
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
    assert_eq!(pool(25).free(), MAX_PRESENT_FENCES);
}
