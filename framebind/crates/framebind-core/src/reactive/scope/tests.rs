use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::CallScopes;
use crate::{Runtime, Scope, create_root_scope, create_scope, effect, memo, on_cleanup, signal};

#[test]
fn disposed_scope_frees_signals_and_effects() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (outside, inner, inner_memo) = rt.enter(|| {
        let outside = signal(0);
        let scope = create_scope(None);
        let r = runs.clone();
        let (inner, inner_memo) = scope.run(|| {
            let inner = signal(1);
            effect(move || {
                outside.get();
                r.set(r.get() + 1);
            });
            (inner, memo(move || inner.get()))
        });
        scope.dispose();
        (outside, inner, inner_memo)
    });

    rt.enter(|| {
        assert!(!inner.is_alive());
        assert!(!inner_memo.is_alive());
        outside.set(1);
    });
    assert_eq!(
        rt.flush().effects_run,
        0,
        "the disposed effect must not run"
    );
    assert_eq!(runs.get(), 1);

    // A freed slot is reused (the arena does not grow), and the old handles still report
    // dead because the slot's generation moved on.
    let slots = rt.slot_count();
    rt.enter(|| {
        let reused = signal(2);
        assert_eq!(rt.slot_count(), slots, "a freed slot is reused");
        assert!(reused.is_alive());
        assert!(!inner.is_alive());
        assert!(!inner_memo.is_alive());
        assert_eq!(reused.get(), 2);
    });
}

#[test]
fn child_scope_disposed_with_parent() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    rt.enter(|| {
        let trigger = signal(0);
        let parent = create_scope(None);
        let child = create_scope(Some(parent));
        let grandchild = create_scope(Some(child));
        let r = runs.clone();
        let s = grandchild.run(|| {
            effect(move || {
                trigger.get();
                r.set(r.get() + 1);
            });
            signal("deep")
        });
        assert!(s.is_alive());

        parent.dispose();
        assert!(!parent.is_alive());
        assert!(!child.is_alive());
        assert!(!grandchild.is_alive());
        assert!(!s.is_alive());
        trigger.set(1);
    });
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(runs.get(), 1);
}

#[test]
fn disposing_a_child_leaves_the_parent() {
    let rt = Runtime::new();
    rt.enter(|| {
        let parent = create_scope(None);
        let child = create_scope(Some(parent));
        let kept = parent.run(|| signal(1));
        child.dispose();
        assert!(parent.is_alive());
        assert!(kept.is_alive());
        // Disposing again, or the parent after the child, is fine.
        child.dispose();
        parent.dispose();
        parent.dispose();
        assert!(!kept.is_alive());
    });
}

#[test]
fn scope_run_is_untracked() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let s = rt.enter(|| {
        let s = signal(0);
        let scope = create_scope(None);
        let r = runs.clone();
        effect(move || {
            r.set(r.get() + 1);
            scope.run(|| s.get());
        });
        s
    });
    rt.enter(|| s.set(1));
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(runs.get(), 1);
}

#[test]
#[should_panic(expected = "scope used after it was disposed")]
fn run_on_disposed_scope_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        scope.dispose();
        scope.run(|| ());
    });
}

#[test]
fn scope_created_in_an_effect_is_disposed_before_its_next_run() {
    let rt = Runtime::new();
    let scopes: Rc<RefCell<Vec<Scope>>> = Rc::new(RefCell::new(Vec::new()));
    let trigger = rt.enter(|| {
        let trigger = signal(0);
        let s = scopes.clone();
        effect(move || {
            trigger.get();
            s.borrow_mut().push(create_scope(None));
        });
        trigger
    });
    rt.enter(|| trigger.set(1));
    rt.flush();
    rt.enter(|| {
        let scopes = scopes.borrow();
        assert!(!scopes[0].is_alive());
        assert!(scopes[1].is_alive());
    });
}

#[test]
fn create_scope_none_is_a_child_of_the_current_scope() {
    let rt = Runtime::new();
    rt.enter(|| {
        let outer = create_root_scope();
        let inner = outer.run(|| create_scope(None));
        outer.dispose();
        assert!(!inner.is_alive());
    });
}

#[test]
fn create_root_scope_survives_its_creator() {
    let rt = Runtime::new();
    let created: Rc<RefCell<Vec<(Scope, Scope)>>> = Rc::new(RefCell::new(Vec::new()));
    let trigger = rt.enter(|| {
        let trigger = signal(0);
        let c = created.clone();
        effect(move || {
            trigger.get();
            c.borrow_mut()
                .push((create_root_scope(), create_scope(None)));
        });
        trigger
    });
    rt.enter(|| trigger.set(1));
    rt.flush();
    rt.enter(|| {
        let (root, child) = created.borrow()[0];
        assert!(
            root.is_alive(),
            "a root scope is not owned by the effect run"
        );
        assert!(!child.is_alive());
    });
}

#[test]
fn current_scope_follows_run_and_effects() {
    let rt = Runtime::new();
    rt.enter(|| {
        assert_eq!(Scope::current(), None);
        let scope = create_root_scope();
        assert_eq!(scope.run(Scope::current), Some(scope));
        let in_effect = Rc::new(Cell::new(None));
        let e = in_effect.clone();
        effect(move || e.set(Scope::current()));
        let run_scope = in_effect.get().expect("an effect run has a scope");
        assert_ne!(run_scope, scope);
        assert!(run_scope.is_alive());
    });
}

#[test]
fn on_cleanup_runs_on_dispose_and_before_rerun() {
    let rt = Runtime::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (scope, trigger) = rt.enter(|| {
        let trigger = signal(0);
        let scope = create_root_scope();
        let l = log.clone();
        scope.run(|| {
            let kept = signal("still readable");
            let l2 = l.clone();
            on_cleanup(move || l2.borrow_mut().push(format!("scope: {}", kept.get())));
            effect(move || {
                let run = trigger.get();
                let l = l.clone();
                on_cleanup(move || l.borrow_mut().push(format!("effect run {run}")));
            });
        });
        (scope, trigger)
    });
    assert!(log.borrow().is_empty());

    rt.enter(|| trigger.set(1));
    rt.flush();
    assert_eq!(*log.borrow(), vec!["effect run 0"]);

    rt.enter(|| scope.dispose());
    // Children before parents; the scope's signals are still readable in its cleanups.
    assert_eq!(
        *log.borrow(),
        vec!["effect run 0", "effect run 1", "scope: still readable"]
    );
    rt.enter(|| scope.dispose());
    assert_eq!(log.borrow().len(), 3, "cleanups run once");
}

#[test]
fn on_cleanup_without_an_owner_never_runs() {
    let rt = Runtime::new();
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    rt.enter(|| on_cleanup(move || r.set(true)));
    drop(rt);
    assert!(!ran.get());
}

#[test]
fn a_panicking_run_restores_the_context() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (outer, tracked) = rt.enter(|| {
        let outer = create_scope(None);
        let tracked = signal(0);
        let r = runs.clone();
        outer.run(|| {
            effect(move || {
                r.set(r.get() + 1);
                let before = Scope::current();
                let inner = create_scope(None);
                let panicked = catch_unwind(AssertUnwindSafe(|| {
                    inner.run(|| {
                        let deeper = create_scope(None);
                        deeper.run(|| {
                            assert_eq!(Scope::current(), Some(deeper));
                            panic!("in a nested run");
                        });
                    });
                }));
                assert!(panicked.is_err());
                assert!(inner.is_alive(), "a panic disposes nothing");
                assert_eq!(Scope::current(), before);
                // Read after the panic: the effect observes again.
                tracked.get();
            });
        });
        assert_eq!(Scope::current(), None);
        (outer, tracked)
    });
    rt.enter(|| tracked.set(1));
    rt.flush();
    assert_eq!(runs.get(), 2, "the read after the panic is tracked");
    rt.enter(|| outer.dispose());
}

#[test]
fn a_scope_disposed_in_its_run_restores_the_context() {
    let rt = Runtime::new();
    rt.enter(|| {
        let outer = create_root_scope();
        outer.run(|| {
            let inner = create_scope(None);
            let value = inner.run(|| {
                inner.dispose();
                7
            });
            assert_eq!(value, 7);
            assert!(!inner.is_alive());
            assert_eq!(Scope::current(), Some(outer));
        });
    });
}

#[test]
fn a_call_after_its_owner_went_is_skipped() {
    let rt = Runtime::new();
    rt.enter(|| {
        let owner = create_root_scope();
        let mut calls = owner.run(CallScopes::new);
        let cleaned = Rc::new(RefCell::new(Vec::new()));
        for n in [1, 2] {
            let c = cleaned.clone();
            let made = calls.run(|| {
                on_cleanup(move || c.borrow_mut().push(n));
                n
            });
            assert_eq!(made, Some(n));
        }
        assert_eq!(*cleaned.borrow(), [1], "a call frees the one before it");
        // The owner goes during a call: that call ends as usual, the next one is skipped.
        assert_eq!(calls.run(|| owner.dispose()), Some(()));
        assert_eq!(*cleaned.borrow(), [1, 2]);
        assert_eq!(calls.run(|| panic!("called without an owner")), None::<()>);
        assert_eq!(Scope::current(), None);
    });
}

#[test]
#[should_panic(expected = "framebind-core handle used outside the Runtime that made it")]
fn a_scope_run_in_another_runtime_panics() {
    let first = Runtime::new();
    let second = Runtime::new();
    let scope = first.enter(create_root_scope);
    second.enter(|| {
        // Slot 0 of the second runtime is alive too: without the check, `scope` would be it.
        create_root_scope();
        scope.run(|| ());
    });
}

#[test]
fn a_call_that_made_nothing_leaves_no_scope() {
    let rt = Runtime::new();
    rt.enter(|| {
        let owner = create_root_scope();
        let mut calls = owner.run(CallScopes::new);
        let before = rt.live_count();
        assert_eq!(calls.run(|| 1), Some(1));
        assert_eq!(rt.live_count(), before, "freed at the call's end");
        assert!(calls.run(|| signal(0)).is_some());
        assert_eq!(rt.live_count(), before + 2, "the call's scope and signal");
        assert_eq!(calls.run(|| 2), Some(2));
        assert_eq!(rt.live_count(), before);
    });
}

#[test]
fn a_panicking_call_is_freed_by_the_next() {
    let rt = Runtime::new();
    rt.enter(|| {
        let owner = create_root_scope();
        let mut calls = owner.run(CallScopes::new);
        let cleaned = Rc::new(Cell::new(0));
        let c = cleaned.clone();
        let panicked = catch_unwind(AssertUnwindSafe(|| -> Option<()> {
            calls.run(|| {
                on_cleanup(move || c.set(c.get() + 1));
                panic!("in a call");
            })
        }));
        assert!(panicked.is_err());
        assert_eq!(Scope::current(), None);
        assert_eq!(cleaned.get(), 0, "kept until the next call");
        assert_eq!(calls.run(|| Scope::current().is_some()), Some(true));
        assert_eq!(cleaned.get(), 1);
    });
}
