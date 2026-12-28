//! Checks that every platform half written in Rust runs over a fake of its system: [`check_half`]
//! over a [`FakeSystem`].
//!
//! It is for the tests of a half and
//! [outside the version promise](framebind_core#what-is-promised).
//!
//! They cover what a keeper alone can get wrong: what protects a secret that it finds, that a
//! secret which is there is never "none", that `delete` and `clear` remove whatever is there, that
//! two halves in one process take turns, and that a half hands `cancel` and `close` on.

mod bench;
mod checks;

use framebind_core::plugin::PlatformHalf;

pub use bench::Bench;
pub use checks::check_half;

/// How a secret stands in a system, as a [`FakeSystem`] is asked to put it there.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Planted {
    /// Whole, and protected by less than hardware.
    InSoftware,
    /// Whole, and its key is held by hardware.
    InHardware,
    /// Changed or cut, in a way that the system tells from "nothing there".
    Damaged,
    /// Whole, and the key that protects it is gone.
    WithoutItsKey,
    /// Written by a newer version of the app, in a form that this one does not know.
    OfAnUnknownVersion,
}

impl Planted {
    const ALL: [Planted; 5] = [
        Planted::InSoftware,
        Planted::InHardware,
        Planted::Damaged,
        Planted::WithoutItsKey,
        Planted::OfAnUnknownVersion,
    ];
}

/// A fake of the system that a half keeps its secrets in, for [`check_half`].
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
pub trait FakeSystem: 'static {
    /// The half as an app registers it.
    type Half: PlatformHalf;

    /// A system that holds nothing, with a [`Bench`] of its own.
    fn new() -> Self;

    /// Its bench. The fake's keeper calls [`Bench::step`] at the start of each call to the system.
    fn bench(&self) -> &Bench;

    /// A half over this system, its engine made with [`Bench::engine`]. Each call gives another
    /// half with its own keeper over the same system.
    fn half(&self) -> Self::Half;

    /// Puts `secret` under `name` without the half, in the form the half would find it. `false`
    /// when this system has no such state.
    fn plant(&self, name: &str, secret: &[u8], planted: Planted) -> bool;

    /// Whether anything is there under `name`, looked at without the half.
    fn holds(&self, name: &str) -> bool;
}
