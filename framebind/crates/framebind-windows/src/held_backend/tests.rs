//! The held backend: the surface call drops it once, the render thread's own drop releases it
//! too, and what comes after the drop is refused or does nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_host::testing::{FakeBackend, Probe, heap};
use framebind_render::backend::{Backend, RenderBackend, RenderError};
use framebind_render::geometry::Size;

use super::{HeldBackend, Release, hold};

/// A held fake backend, its release, its probe and the count of the release's signals.
fn held() -> (HeldBackend, Arc<Release>, Probe, Arc<AtomicUsize>) {
    let (fake, probe) = FakeBackend::new();
    let signals = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&signals);
    let signal = Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let (backend, release) = hold(Box::new(fake), signal);
    (backend, release, probe, signals)
}

#[test]
fn the_surface_call_drops_the_backend_once() {
    let (backend, release, probe, signals) = held();
    assert!(!release.is_released());
    let call = release.drop_call();
    call();
    assert!(release.is_released());
    assert!(probe.was_dropped.load(Ordering::SeqCst));
    call();
    drop(backend);
    assert_eq!(signals.load(Ordering::SeqCst), 1, "one drop, one signal");
}

#[test]
fn the_render_threads_own_drop_releases_it() {
    let (backend, release, probe, signals) = held();
    drop(backend);
    assert!(release.is_released());
    assert!(probe.was_dropped.load(Ordering::SeqCst));
    assert_eq!(signals.load(Ordering::SeqCst), 1);
}

#[test]
fn the_backend_drops_on_the_thread_of_the_call() {
    let (backend, release, probe, _) = held();
    let call = release.drop_call();
    std::thread::Builder::new()
        .name("framebind-render".into())
        .spawn(move || call())
        .expect("a thread")
        .join()
        .expect("no panic");
    let dropped_on = probe.dropped.try_recv().expect("dropped once");
    assert_eq!(dropped_on, "framebind-render");
    drop(backend);
}

#[test]
fn a_released_backend_refuses_to_draw() {
    let (mut backend, release, _probe, _) = held();
    release.drop_call()();
    assert!(matches!(backend.redraw(), Err(RenderError::SurfaceLost)));
    assert!(backend.resize(Size { w: 10, h: 10 }).is_ok());
    assert!(!backend.stale());
    assert!(backend.take_warnings().is_empty());
    assert_eq!(backend.presented_frames(), 0);
}

#[test]
fn a_held_backend_forwards_each_call() {
    let (mut backend, _release, probe, _) = held();
    let size = Size { w: 300, h: 200 };
    assert!(backend.resize(size).is_ok());
    assert_eq!(*probe.resizes.lock().expect("resizes lock"), [size]);
    assert!(!probe.was_dropped.load(Ordering::SeqCst));
}

#[test]
fn reading_a_held_backend_makes_no_heap_operation() {
    let (backend, _release, _probe, _) = held();
    // The first lock: on Apple targets std's lock is made on its first use.
    assert!(!backend.stale());
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        assert!(!backend.stale());
        let _ = backend.presented_frames();
    });
    assert_eq!(ops, 0);
}
