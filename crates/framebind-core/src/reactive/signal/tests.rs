use std::cell::Cell;
use std::rc::Rc;

use crate::{Runtime, create_scope, effect, signal, untrack};

#[test]
fn untrack_does_not_subscribe() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (tracked, untracked) = rt.enter(|| {
        let tracked = signal(0);
        let untracked = signal(0);
        let r = runs.clone();
        effect(move || {
            r.set(r.get() + 1);
            tracked.get();
            untrack(|| untracked.get());
            untracked.get_untracked();
        });
        (tracked, untracked)
    });
    assert_eq!(runs.get(), 1);

    rt.enter(|| untracked.set(1));
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(runs.get(), 1);

    rt.enter(|| tracked.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 2);
}

#[test]
fn set_get_update_round_trip() {
    let rt = Runtime::new();
    rt.enter(|| {
        let s = signal(String::from("a"));
        s.set(String::from("b"));
        s.update(|v| v.push('c'));
        assert_eq!(s.get(), "bc");
        assert_eq!(s.with(|v| v.len()), 2);
    });
}

#[test]
fn nested_reads_of_one_signal_are_allowed() {
    let rt = Runtime::new();
    rt.enter(|| {
        let s = signal(vec![1, 2, 3]);
        let total = s.with(|outer| outer.len() + s.with(|inner| inner.len()));
        assert_eq!(total, 6);
    });
}

#[test]
fn set_inside_with_keeps_the_old_value_for_the_reader() {
    let rt = Runtime::new();
    rt.enter(|| {
        let s = signal(1);
        let seen = s.with(|v| {
            s.set(2);
            *v
        });
        assert_eq!(seen, 1);
        assert_eq!(s.get(), 2);
    });
}

#[test]
#[should_panic(expected = "signal used after its scope was disposed")]
fn disposed_signal_read_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        let s = scope.run(|| signal(1));
        scope.dispose();
        s.get();
    });
}

#[test]
#[should_panic(expected = "signal used after its scope was disposed")]
fn disposed_signal_write_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = create_scope(None);
        let s = scope.run(|| signal(1));
        scope.dispose();
        s.set(2);
    });
}

#[test]
#[should_panic(expected = "signal read while it is being updated")]
fn read_inside_own_update_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let s = signal(1);
        s.update(|v| *v += s.get());
    });
}

#[test]
#[should_panic(expected = "signal updated while it is being read")]
fn update_inside_own_with_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let s = signal(1);
        s.with(|_| s.update(|v| *v += 1));
    });
}

#[test]
fn panic_inside_update_keeps_the_signal_usable() {
    let rt = Runtime::new();
    let s = rt.enter(|| signal(1));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(|| s.update(|_| panic!("boom")));
    }));
    assert!(result.is_err());
    assert_eq!(rt.enter(|| s.get()), 1);
}

#[test]
fn try_accessors_on_a_live_signal() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let s = rt.enter(|| {
        let s = signal(String::from("a"));
        let r = runs.clone();
        effect(move || {
            s.try_with(|v| v.len());
            r.set(r.get() + 1);
        });
        s
    });
    rt.enter(|| {
        assert_eq!(s.try_get().as_deref(), Some("a"));
        assert_eq!(s.try_with(String::len), Some(1));
        assert_eq!(s.try_set(String::from("b")), Some(()));
        assert_eq!(s.try_update(|v| v.push('c')), Some(()));
        assert_eq!(s.try_update(|v| v.len()), Some(2));
        assert_eq!(s.get(), "bc");
    });
    // `try_with` subscribes like `with`, and the writes notified the effect.
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 2);
}

#[test]
fn try_accessors_on_a_disposed_signal_give_none() {
    let rt = Runtime::new();
    let token = Rc::new(());
    rt.enter(|| {
        let scope = create_scope(None);
        let (s, held) = scope.run(|| (signal(1), signal(Rc::new(()))));
        scope.dispose();
        assert_eq!(s.try_get(), None);
        assert_eq!(s.try_with(|v| *v), None);
        let mut called = false;
        let updated = s.try_update(|v| {
            called = true;
            *v += 1;
        });
        assert_eq!(updated, None);
        assert!(!called, "the closure does not run");
        assert_eq!(s.try_set(2), None);
        assert_eq!(held.try_set(token.clone()), None);
    });
    assert_eq!(Rc::strong_count(&token), 1, "a refused value is dropped");
}

#[test]
#[should_panic(expected = "framebind-core reactive API used outside Runtime::enter")]
fn signal_outside_enter_panics() {
    signal(1);
}
