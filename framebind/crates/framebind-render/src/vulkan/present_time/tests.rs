use super::*;

#[test]
fn display_timing_off_never_chains() {
    for desired in [None, Some(0), Some(123_456_789)] {
        for set in [false, true] {
            let plan = plan_present_time(false, desired, set, 7);
            assert!(plan.time.is_none());
            // The state is as it was: nothing was sent.
            assert_eq!(plan.window_timestamp_set, set);
            assert_eq!(plan.next_present_id, 7);
        }
    }
}

#[test]
fn a_time_is_chained_and_sets_the_window_flag() {
    for set in [false, true] {
        let plan = plan_present_time(true, Some(123_456_789), set, 7);
        let time = plan.time.expect("a time");
        assert_eq!(time.desired_present_time, 123_456_789);
        assert_eq!(time.present_id, 7);
        assert!(plan.window_timestamp_set);
        assert_eq!(plan.next_present_id, 8);
    }
}

#[test]
fn no_time_after_a_time_chains_auto_and_clears_the_flag() {
    for desired in [None, Some(0)] {
        let plan = plan_present_time(true, desired, true, 7);
        let time = plan.time.expect("the automatic time");
        assert_eq!(time.desired_present_time, AUTO_PRESENT_TIME_NS);
        assert_eq!(time.present_id, 7);
        assert!(!plan.window_timestamp_set);
        assert_eq!(plan.next_present_id, 8);
    }
}

#[test]
fn no_time_with_the_flag_clear_chains_nothing() {
    for desired in [None, Some(0)] {
        let plan = plan_present_time(true, desired, false, 7);
        assert!(plan.time.is_none());
        assert!(!plan.window_timestamp_set);
        assert_eq!(plan.next_present_id, 7);
    }
}

#[test]
fn the_automatic_time_casts_to_the_window_constant() {
    // `NATIVE_WINDOW_TIMESTAMP_AUTO` in `system/window.h`, the value libvulkan's cast gives.
    assert_eq!(AUTO_PRESENT_TIME_NS as i64, i64::MIN);
}

#[test]
fn a_timed_present_then_an_untimed_one_then_another_chains_nothing() {
    // The sequence of a frame and its redraws: the time, then the automatic reset once, then
    // nothing while the window stays automatic.
    let timed = plan_present_time(true, Some(1_000), false, 0);
    let reset = plan_present_time(
        true,
        None,
        timed.window_timestamp_set,
        timed.next_present_id,
    );
    let after = plan_present_time(
        true,
        None,
        reset.window_timestamp_set,
        reset.next_present_id,
    );
    assert_eq!(timed.time.map(|t| t.desired_present_time), Some(1_000));
    assert_eq!(
        reset.time.map(|t| t.desired_present_time),
        Some(AUTO_PRESENT_TIME_NS)
    );
    assert!(after.time.is_none());
}

#[test]
fn the_present_id_wraps() {
    let plan = plan_present_time(true, Some(5), false, u32::MAX);
    assert_eq!(plan.next_present_id, 0);
}

#[test]
fn the_backend_does_not_judge_the_hosts_time() {
    // The backend only refuses to pass none as a time.
    let plan = plan_present_time(true, Some(u64::MAX), false, 0);
    assert_eq!(plan.time.expect("a time").desired_present_time, u64::MAX);
}

#[test]
fn chaining_follows_the_plan() {
    let times = [vk::PresentTimeGOOGLE::default()];
    let mut times_info = vk::PresentTimesInfoGOOGLE::default().times(&times);
    let expected = (&raw const times_info).cast::<std::ffi::c_void>();
    let chained = plan_present_time(true, Some(5), false, 0);
    let present = chain_present_time(vk::PresentInfoKHR::default(), &mut times_info, &chained);
    assert_eq!(present.p_next, expected);

    let mut times_info = vk::PresentTimesInfoGOOGLE::default().times(&times);
    let none = plan_present_time(true, None, false, 0);
    let present = chain_present_time(vk::PresentInfoKHR::default(), &mut times_info, &none);
    assert!(present.p_next.is_null());

    // The automatic present is chained too.
    let mut times_info = vk::PresentTimesInfoGOOGLE::default().times(&times);
    let expected = (&raw const times_info).cast::<std::ffi::c_void>();
    let auto = plan_present_time(true, None, true, 0);
    let present = chain_present_time(vk::PresentInfoKHR::default(), &mut times_info, &auto);
    assert_eq!(present.p_next, expected);
}

#[test]
fn the_state_follows_each_present() {
    let mut state = PresentTimeState::default();
    let timed = state.next(true, Some(1_000));
    assert_eq!(timed.time.map(|t| t.present_id), Some(0));
    // The next present without a time resets the window once, then chains nothing.
    let reset = state.next(true, None);
    assert_eq!(
        reset.time.map(|t| (t.present_id, t.desired_present_time)),
        Some((1, AUTO_PRESENT_TIME_NS))
    );
    assert!(state.next(true, None).time.is_none());
    // A device without the extension leaves the state as it was.
    assert!(state.next(false, Some(5)).time.is_none());
    let timed = state.next(true, Some(7));
    assert_eq!(timed.time.map(|t| t.present_id), Some(2));
    assert!(state.next(false, None).time.is_none());
    assert!(
        state.next(true, None).time.is_some(),
        "the time is still on the window"
    );
}

#[test]
fn the_present_chains_what_the_plan_returns() {
    // The present path (`Draw::present`) is the one `vkQueuePresentKHR` call of the Vulkan
    // backend, and it needs a device; this guards its two lines: the plan comes from the
    // backend's state, and the chain follows the plan.
    let frame = include_str!("../frame.rs");
    assert!(frame.contains(".next_present_time(self.desired_present_ns)"));
    assert!(frame.contains("chain_present_time(present, &mut times_info, &plan)"));
    assert_eq!(frame.matches("queue_present(").count(), 1);
}
