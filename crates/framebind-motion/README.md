# framebind-motion

Motion helpers for Framebind, a Rust GPU UI framework, built on the animations of
`framebind-core`:

- `animated_show` fades a child in and out and animates its height.
- `cross_fade` fades from one keyed child to the next.
- `animated_size` animates a box to its child's new size.

The default motions are those of Jetpack Compose: a spring for `animated_show` and
`animated_size`, and a 300 ms tween along `Easing::FastOutSlowIn` for `cross_fade`. The helpers ask
for frames only while they move.

The crate depends on `framebind-core` only, not on `framebind-widgets`, and forbids `unsafe` code.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
