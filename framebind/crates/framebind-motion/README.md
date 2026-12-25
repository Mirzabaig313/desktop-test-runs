# framebind-motion

Motion helpers for Framebind, a Rust GPU UI framework, built on `framebind-core`'s animation:

- `animated_show` fades a child in and out and grows and shrinks its height.
- `cross_fade` fades from one keyed child to the next.
- `animated_size` moves a box to its child's new size.

The defaults are Compose's: a show and hide and a size run the spring of `fadeIn`, `expandIn` and
`animateContentSize`, and a cross-fade runs `tween()`, 300 ms along `Easing::FastOutSlowIn`. Each
helper asks for frames only while it moves.

The crate uses `framebind-core` only, not `framebind-widgets`, and forbids `unsafe` code.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which compares the crate with a record in the
Framebind repository.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
