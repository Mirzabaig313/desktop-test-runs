//! Records the public surface of the crate, so that a change to it is deliberate.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate exports. A removed or renamed item fails to compile here.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_notice_center::testing::{
        Asked, CenterState, DelegateHolder, FakeCenter, FakeNotice, MAX_KEPT_SCHEDULED, PostAnswer,
        Posted, PostedDetails, notices,
    };
    use framebind_notice_center::wait::{Answer, Bound, Done, ask};
    use framebind_notice_center::{
        Arrival, Authorization, MAX_NOTICE_NAMES, MAX_NOTICE_OWNERS, MAX_NOTICE_WAIT_MS, Names,
        Notice, NoticeError, NoticeOwner, Notices, PendingRemoval, Presentation, RegisterError,
        Removal, SECOND_REMOVAL_MS, ShowAnswer, Tap,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-notice-center");
}
