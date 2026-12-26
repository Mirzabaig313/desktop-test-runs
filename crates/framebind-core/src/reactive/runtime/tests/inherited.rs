//! The values kept on the owner scopes: which scope one is found from, when it drops, and what
//! is refused. These call the crate-private `provide_here`, which keeps a value on the current
//! scope. The public `provide`, a view, is tested in `src/tests/inherited.rs`; the heap counts
//! are in `framebind-widgets/src/tests/inherited.rs`, where the counting allocator is.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::super::Kind;
use super::super::inherited::{provide_here, provide_to};
use crate::reactive::CallScopes;
use crate::tests::inherited::{Level, level};
use crate::{
    Runtime, Scope, Signal, app_local, create_root_scope, create_scope, effect, inherited, memo,
    on_cleanup, signal,
};

#[derive(Debug, PartialEq)]
struct Name(&'static str);

#[test]
fn a_nested_provide_shadows_the_outer() {
    let rt = Runtime::new();
    rt.enter(|| {
        let outer = create_scope(None);
        outer.run(|| provide_here(Level(1)));
        let inner = create_scope(Some(outer));
        inner.run(|| {
            assert_eq!(level(), Some(1), "the outer one until it provides its own");
            provide_here(Level(2));
        });
        let below = create_scope(Some(inner));
        assert_eq!(below.run(level), Some(2), "the nearest");
        assert_eq!(outer.run(level), Some(1), "the outer scope keeps its own");
        inner.dispose();
        assert_eq!(create_scope(Some(outer)).run(level), Some(1));
    });
}

#[test]
fn values_of_two_types_live_side_by_side() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        scope.run(|| {
            provide_here(Level(1));
            assert_eq!(inherited::<Name>(), None, "another type is another value");
            provide_here(Name("a"));
            assert_eq!(level(), Some(1));
            assert_eq!(inherited::<Name>().as_deref(), Some(&Name("a")));
            provide_here(Rc::new(Name("b")));
            let name = inherited::<Name>();
            assert_eq!(name.as_deref(), Some(&Name("a")), "an `Rc` is a type too");
        });
    });
}

#[test]
fn the_value_drops_with_its_scope() {
    let rt = Runtime::new();
    let provided = |value: &Rc<()>| provide_here(Rc::clone(value));
    rt.enter(|| {
        let parent = create_scope(None);
        let child = create_scope(Some(parent));
        let (above, below) = (Rc::new(()), Rc::new(()));
        parent.run(|| provided(&above));
        child.run(|| provided(&below));
        assert_eq!((Rc::strong_count(&above), Rc::strong_count(&below)), (2, 2));
        child.dispose();
        assert_eq!(Rc::strong_count(&below), 1, "gone with its own scope");
        assert_eq!(Rc::strong_count(&above), 2, "the scope above keeps its own");

        let child = create_scope(Some(parent));
        child.run(|| provided(&below));
        parent.dispose();
        assert_eq!((Rc::strong_count(&above), Rc::strong_count(&below)), (1, 1));
    });
}

#[test]
fn a_cleanup_runs_before_the_value_drops() {
    let rt = Runtime::new();
    let kept = Rc::new(Cell::new(None));
    let k = Rc::clone(&kept);
    rt.enter(|| {
        let scope = create_scope(None);
        scope.run(|| {
            provide_here(Level(1));
            let value = Rc::downgrade(&inherited::<Level>().expect("just provided"));
            on_cleanup(move || k.set(value.upgrade().map(|value| value.0)));
        });
        scope.dispose();
    });
    assert_eq!(kept.get(), Some(1));
}

#[test]
fn the_value_drops_with_its_runtime() {
    let rt = Runtime::new();
    let weak: Weak<Level> = rt.enter(|| {
        create_scope(None).run(|| {
            provide_here(Level(1));
            Rc::downgrade(&inherited::<Level>().expect("just provided"))
        })
    });
    assert!(weak.upgrade().is_some(), "kept while the scope lives");
    drop(rt);
    assert!(weak.upgrade().is_none());
}

/// What a value saw when it dropped: whether the signal made beside it was alive, and the
/// nearest value of its own type.
type Seen = Rc<RefCell<Vec<(bool, Option<u32>)>>>;

/// A value whose `Drop` calls the reactive API, which panics while the graph is borrowed.
struct AsksOnDrop {
    number: u32,
    beside: Signal<u32>,
    seen: Seen,
}

impl Drop for AsksOnDrop {
    fn drop(&mut self) {
        let nearest = inherited::<AsksOnDrop>().map(|found| found.number);
        self.seen
            .borrow_mut()
            .push((self.beside.is_alive(), nearest));
    }
}

#[test]
fn provide_twice_replaces_and_drops() {
    let rt = Runtime::new();
    let seen: Seen = Rc::default();
    rt.enter(|| {
        let scope = create_scope(None);
        scope.run(|| {
            let beside = signal(0);
            for number in [1, 2] {
                let seen = Rc::clone(&seen);
                provide_here(AsksOnDrop {
                    number,
                    beside,
                    seen,
                });
            }
            let found = inherited::<AsksOnDrop>().map(|found| found.number);
            assert_eq!(found, Some(2));
        });
        // The first one dropped at the second `provide`, with the second already in place.
        assert_eq!(*seen.borrow(), [(true, Some(2))]);
        scope.dispose();
        // The second one dropped once everything its scope held was freed.
        assert_eq!(*seen.borrow(), [(true, Some(2)), (false, None)]);
    });
}

#[test]
fn a_lookup_makes_no_reactive_node() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0_u32));
    let scope = rt.enter(|| create_scope(None));
    let r = Rc::clone(&runs);
    rt.enter(|| {
        scope.run(|| {
            provide_here(Level(1));
            effect(move || {
                r.set(r.get() + 1);
                let _ = level();
            });
            let before = rt.live_count();
            assert_eq!(level(), Some(1));
            assert_eq!(rt.live_count(), before);
        });
    });
    rt.enter(|| scope.run(|| provide_here(Level(2))));
    assert_eq!(rt.flush().effects_run, 0, "a lookup subscribes to nothing");
    assert_eq!(runs.get(), 1);
}

#[test]
fn a_provided_signal_is_tracked_where_read() {
    let rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    let size = rt.enter(|| {
        let size = signal(1_u32);
        create_scope(None).run(|| {
            provide_here(size);
            effect(move || {
                let size = inherited::<Signal<u32>>().expect("provided above");
                s.borrow_mut().push(size.get());
            });
        });
        size
    });
    rt.enter(|| size.set(2));
    rt.flush();
    assert_eq!(*seen.borrow(), [1, 2]);
}

#[test]
fn a_calls_value_lasts_until_the_next() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        let mut calls = scope.run(CallScopes::new);
        let value = Rc::new(());
        let _ = calls.run(|| provide_here(Rc::clone(&value)));
        assert_eq!(Rc::strong_count(&value), 2, "kept after the call");
        assert!(scope.run(inherited::<Rc<()>>).is_none(), "not in its view");
        let _ = calls.run(|| ());
        assert_eq!(Rc::strong_count(&value), 1, "gone at the next call");
    });
}

#[test]
fn an_effect_runs_value_goes_before_the_next() {
    let rt = Runtime::new();
    let found = Rc::new(RefCell::new(Vec::new()));
    let f = Rc::clone(&found);
    let again = rt.enter(|| {
        let again = signal(());
        create_scope(None).run(|| {
            provide_here(Level(1));
            effect(move || {
                again.get();
                f.borrow_mut().push(level());
                provide_here(Level(2));
            });
        });
        again
    });
    rt.enter(|| again.set(()));
    rt.flush();
    assert_eq!(*found.borrow(), [Some(1), Some(1)]);
}

/// An app-local value whose `Default` looks for a [`Level`].
struct LooksInDefault(Option<u32>);

impl Default for LooksInDefault {
    fn default() -> LooksInDefault {
        LooksInDefault(level())
    }
}

#[test]
fn code_with_no_owner_inherits_nothing() {
    let rt = Runtime::new();
    let in_cleanup = Rc::new(Cell::new(Some(Some(0))));
    let c = Rc::clone(&in_cleanup);
    rt.enter(|| {
        assert_eq!(level(), None, "the top level");
        let scope = create_scope(None);
        scope.run(|| {
            provide_here(Level(1));
            on_cleanup(move || c.set(Some(level())));
            assert_eq!(create_root_scope().run(level), None, "a root scope");
            assert_eq!(app_local::<LooksInDefault>().0, None, "a `Default`");
            assert_eq!(level(), Some(1), "and its own scope still does");
        });
        scope.dispose();
    });
    assert_eq!(in_cleanup.get(), Some(None), "a cleanup");
}

#[test]
fn another_app_on_the_thread_sees_nothing() {
    let (outer, inner) = (Runtime::new(), Runtime::new());
    outer.enter(|| {
        create_scope(None).run(|| {
            provide_here(Level(1));
            inner.enter(|| {
                assert_eq!(level(), None);
                assert_eq!(create_scope(None).run(level), None);
            });
            assert_eq!(level(), Some(1));
        });
    });
}

#[test]
fn a_disposed_owner_keeps_and_finds_nothing() {
    let rt = Runtime::new();
    rt.enter(|| {
        let value = Rc::new(());
        let above = create_scope(None);
        above.run(|| provide_here(Level(1)));
        let scope = create_scope(Some(above));
        scope.run(|| {
            assert_eq!(level(), Some(1));
            scope.dispose();
            provide_here(Rc::clone(&value));
            assert_eq!(Rc::strong_count(&value), 1, "dropped at once");
            assert_eq!(level(), None, "its chain is gone with it");
        });
    });
}

#[test]
#[should_panic(expected = "provide called with no current scope")]
fn provide_here_without_an_owner_panics() {
    Runtime::new().enter(|| provide_here(Level(1)));
}

#[test]
#[should_panic(expected = "provide called with no current scope")]
fn provide_here_in_a_cleanup_panics() {
    Runtime::new().enter(|| {
        let scope = create_scope(None);
        scope.run(|| on_cleanup(|| provide_here(Level(1))));
        scope.dispose();
    });
}

#[test]
#[should_panic(expected = "used outside Runtime::enter")]
fn provide_here_outside_the_runtime_panics() {
    provide_here(Level(1));
}

#[test]
#[should_panic(expected = "used outside Runtime::enter")]
fn inherited_outside_the_runtime_panics() {
    let _ = level();
}

#[test]
fn provide_to_keeps_the_value_below_only() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        scope.run(|| {
            provide_here(Level(1));
            let inside = provide_to(Level(2), || (Scope::current(), level()));
            assert_eq!(inside.1, Some(2));
            assert_ne!(inside.0, Some(scope), "a scope of its own");
            assert_eq!(level(), Some(1), "the outer value is as it was");
        });
        let made = rt.live_count();
        scope.dispose();
        assert_eq!(
            (made, rt.live_count()),
            (2, 0),
            "and it goes with the outer"
        );
    });
}

#[test]
fn provide_to_without_an_owner_makes_nothing() {
    let rt = Runtime::new();
    let value = Rc::new(());
    let ran = Rc::new(Cell::new(false));
    let (v, r) = (Rc::clone(&value), Rc::clone(&ran));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(|| provide_to(v, || r.set(true)));
    }));
    assert!(panicked.is_err());
    assert!(!ran.get());
    assert_eq!(Rc::strong_count(&value), 1);
    assert_eq!(rt.live_count(), 0, "no scope left behind");
}

#[test]
fn provide_to_in_a_disposed_scope_keeps_nothing() {
    let rt = Runtime::new();
    rt.enter(|| {
        let value = Rc::new(());
        let scope = create_scope(None);
        scope.run(|| {
            scope.dispose();
            let found = provide_to(Rc::clone(&value), || inherited::<Rc<()>>().is_some());
            assert!(!found);
            assert_eq!(Rc::strong_count(&value), 1);
        });
    });
    assert_eq!(rt.live_count(), 0);
}

#[test]
fn a_memo_finds_the_value_where_made() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        let found = scope.run(|| {
            provide_here(Level(1));
            memo(level)
        });
        // Read for the first time from outside, where nothing is provided.
        assert_eq!(found.get(), Some(1));
    });
}

/// A value whose `Drop` disposes a scope and reads a signal of it.
struct DisposesOnDrop {
    scope: Scope,
    signal: Signal<u32>,
    seen: Rc<RefCell<Vec<Option<u32>>>>,
}

impl Drop for DisposesOnDrop {
    fn drop(&mut self) {
        let before = self.signal.try_get();
        self.scope.dispose();
        self.seen.borrow_mut().push(before);
    }
}

#[test]
fn a_drop_may_dispose_a_scope() {
    let rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    rt.enter(|| {
        let value = || {
            let scope = create_root_scope();
            let signal = scope.run(|| signal(7));
            let seen = Rc::clone(&seen);
            DisposesOnDrop {
                scope,
                signal,
                seen,
            }
        };
        let holder = create_scope(None);
        holder.run(|| provide_here(value()));
        let before = rt.live_count();
        holder.run(|| provide_here(value()));
        assert_eq!(*seen.borrow(), [Some(7)], "replaced");
        assert_eq!(rt.live_count(), before, "the first one's scope is gone");
        holder.dispose();
        assert_eq!(*seen.borrow(), [Some(7), Some(7)], "disposed");
        assert_eq!(rt.live_count(), 0);
        create_scope(None).run(|| provide_here(value()));
    });
    drop(rt);
    // The graph is gone by then: the signal is dead, and disposing again does nothing.
    assert_eq!(*seen.borrow(), [Some(7), Some(7), None], "the app's drop");
}

/// Every signal, memo, effect and scope holds a `Kind`, so a field that grows it costs each one.
#[test]
#[cfg(target_pointer_width = "64")]
fn a_node_kind_is_48_bytes() {
    assert_eq!(size_of::<Kind>(), 48);
}
