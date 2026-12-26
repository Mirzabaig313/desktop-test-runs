//! `app_local`: one value per type per app, made on first use, dropped with its app's runtime.
//! The heap counts of a read are in `framebind-android/src/host/tests/app_local.rs`, where the
//! counting allocator is.

use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::rc::{Rc, Weak};

use crate::{Runtime, Scope, Signal, app_local, create_scope, effect, signal};

#[derive(Default)]
struct Probe(Cell<u32>);

#[test]
fn two_apps_on_one_thread_each_see_their_own_value() {
    let (a, b) = (Runtime::new(), Runtime::new());
    a.enter(|| app_local::<Probe>().0.set(1));
    b.enter(|| app_local::<Probe>().0.set(2));
    assert_eq!(a.enter(|| app_local::<Probe>().0.get()), 1);
    assert_eq!(b.enter(|| app_local::<Probe>().0.get()), 2);
}

thread_local! {
    /// How many times [`Counted`]'s `Default` ran on this thread.
    static MADE: Cell<u32> = const { Cell::new(0) };
}

struct Counted;

impl Default for Counted {
    fn default() -> Counted {
        MADE.with(|n| n.set(n.get() + 1));
        Counted
    }
}

#[test]
fn app_local_makes_the_value_once() {
    let rt = Runtime::new();
    let made_before = MADE.with(Cell::get);
    let (first, second) = rt.enter(|| (app_local::<Counted>(), app_local::<Counted>()));
    assert!(Rc::ptr_eq(&first, &second), "the same value");
    assert_eq!(MADE.with(Cell::get), made_before + 1, "made once");
}

/// What [`ReadsOnDrop`]'s `Drop` read: `None` until it ran.
type Seen = Rc<Cell<Option<Option<u8>>>>;

/// A value whose `Drop` reads a signal of its own runtime and records what it saw.
#[derive(Default)]
struct ReadsOnDrop {
    signal: Cell<Option<Signal<u8>>>,
    seen: RefCell<Option<Seen>>,
}

impl Drop for ReadsOnDrop {
    fn drop(&mut self) {
        if let (Some(signal), Some(seen)) = (self.signal.get(), self.seen.borrow_mut().take()) {
            seen.set(Some(signal.try_get()));
        }
    }
}

#[test]
fn an_app_local_value_drops_with_its_runtime_while_it_is_current() {
    let rt = Runtime::new();
    let seen: Seen = Rc::default();
    let weak: Weak<ReadsOnDrop> = rt.enter(|| {
        let value = app_local::<ReadsOnDrop>();
        value.signal.set(Some(signal(7)));
        *value.seen.borrow_mut() = Some(Rc::clone(&seen));
        Rc::downgrade(&value)
    });
    assert!(weak.upgrade().is_some(), "kept while the app lives");
    drop(rt);
    assert!(weak.upgrade().is_none(), "dropped with the runtime");
    assert_eq!(
        seen.get(),
        Some(None),
        "its runtime was current and its graph already gone"
    );
}

#[test]
#[should_panic(expected = "used outside Runtime::enter")]
fn app_local_outside_runtime_enter_panics_with_the_named_message() {
    let _ = app_local::<Probe>();
}

#[test]
fn a_nested_app_sees_its_own_value_and_the_outer_app_its_own_after() {
    let (outer, inner) = (Runtime::new(), Runtime::new());
    outer.enter(|| {
        app_local::<Probe>().0.set(1);
        inner.enter(|| {
            assert_eq!(app_local::<Probe>().0.get(), 0, "the inner app's own value");
            app_local::<Probe>().0.set(2);
        });
        assert_eq!(app_local::<Probe>().0.get(), 1, "the outer app's again");
    });
    assert_eq!(inner.enter(|| app_local::<Probe>().0.get()), 2);
}

/// A value whose `Default` makes a signal.
struct MakesSignal(Signal<u32>);

impl Default for MakesSignal {
    fn default() -> MakesSignal {
        MakesSignal(signal(0))
    }
}

#[test]
fn a_signal_made_by_an_app_local_default_lives_as_long_as_the_app() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        scope.run(app_local::<MakesSignal>);
        scope.dispose();
        assert!(
            app_local::<MakesSignal>().0.is_alive(),
            "not owned by the scope that asked first"
        );
    });
}

/// A value whose `Default` reads the signal of another app-local value.
struct ReadsSignal;

impl Default for ReadsSignal {
    fn default() -> ReadsSignal {
        let _ = app_local::<MakesSignal>().0.get();
        ReadsSignal
    }
}

#[test]
fn an_app_local_default_subscribes_no_effect_to_what_it_reads() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0_u32));
    let read = rt.enter(|| {
        let read = app_local::<MakesSignal>().0;
        let r = Rc::clone(&runs);
        effect(move || {
            r.set(r.get() + 1);
            let _ = app_local::<ReadsSignal>();
        });
        read
    });
    assert_eq!(runs.get(), 1);
    rt.enter(|| read.set(1));
    rt.flush();
    assert_eq!(runs.get(), 1, "the effect read nothing itself");
}

/// A value whose `Drop` asks for another app-local value: the runtime is dropping its list.
#[derive(Default)]
struct AsksOnDrop;

impl Drop for AsksOnDrop {
    fn drop(&mut self) {
        let _ = app_local::<Probe>();
    }
}

/// In every build: a value made then would drop after the runtime is left, with no runtime or
/// another app's current.
#[test]
#[should_panic(expected = "app_local called while its runtime drops its app-local values")]
fn app_local_in_the_drop_of_an_app_local_value_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let _ = app_local::<AsksOnDrop>();
    });
    drop(rt);
}

thread_local! {
    /// How many times [`FailsFirst`]'s `Default` ran on this thread.
    static TRIES: Cell<u32> = const { Cell::new(0) };
}

/// A value whose first `Default` on a thread panics, and whose later ones succeed.
struct FailsFirst;

impl Default for FailsFirst {
    fn default() -> FailsFirst {
        let n = TRIES.with(|n| n.replace(n.get() + 1));
        assert!(n > 0, "the first try fails");
        FailsFirst
    }
}

#[test]
fn a_panicking_default_stores_nothing_and_restores_the_observer_and_owner() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0_u32));
    let r = Rc::clone(&runs);
    let inner = Rc::clone(&rt.inner);
    let read = rt.enter(|| {
        let read = signal(0_u32);
        effect(move || {
            r.set(r.get() + 1);
            if r.get() > 1 {
                return;
            }
            let entries = inner.extensions.borrow().len();
            let owner = Scope::current();
            let made = panic::catch_unwind(AssertUnwindSafe(app_local::<FailsFirst>));
            assert!(made.is_err(), "the first `Default` panicked");
            assert_eq!(inner.extensions.borrow().len(), entries, "nothing stored");
            assert_eq!(Scope::current(), owner, "the owner is back");
            // Read after the panic: the effect subscribes only if its observer is back.
            let _ = read.get();
        });
        read
    });
    assert_eq!(runs.get(), 1);
    rt.enter(|| read.set(1));
    rt.flush();
    assert_eq!(runs.get(), 2, "the observer was restored");
    rt.enter(|| {
        let _ = app_local::<FailsFirst>();
    });
    assert_eq!(TRIES.with(Cell::get), 2, "made afresh on the next call");
}
