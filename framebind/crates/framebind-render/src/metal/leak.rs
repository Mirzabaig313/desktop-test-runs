//! What the renderer leaves alive on purpose. A texture the GPU may still use is never released:
//! tests count each one handed to a leak, since a hold on the texture cannot be told from a
//! transient one Metal's own threads take.

/// Notes that `count` textures were handed to a leak. Counts nothing outside tests.
pub(super) fn note(count: usize) {
    #[cfg(test)]
    COUNT.with(|total| total.set(total.get() + count));
    #[cfg(not(test))]
    let _ = count;
}

#[cfg(test)]
thread_local! {
    static COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The textures handed to a leak on this thread while `f` runs.
#[cfg(test)]
pub(super) fn leaked_by(f: impl FnOnce()) -> usize {
    COUNT.with(|total| total.set(0));
    f();
    COUNT.with(std::cell::Cell::get)
}
