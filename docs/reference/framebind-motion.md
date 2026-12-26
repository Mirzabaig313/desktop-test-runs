# framebind-motion reference

`framebind-motion` is the crate for the framework's motion helpers: a child that is shown and
hidden with motion (`animated_show`), a fade from one keyed child to the next (`cross_fade`) and
a box that moves to its child's size (`animated_size`). It is built on `framebind-core`'s
animation and uses no other framework crate, not `framebind-widgets` either
([AGENTS.md](../../AGENTS.md), guideline 22). An app crate depends on it beside
`framebind-widgets`.

Its recorded public surface is
[`docs/public-api/framebind-motion.txt`](../public-api/framebind-motion.txt), which its
`public_api` test checks. It has no `unsafe` code (`#![forbid(unsafe_code)]`).

## What the helpers share

- **Frames.** A helper asks for frames only while it moves. At rest it asks for none and a
  repainted frame touches no heap.
- **Reduce motion.** While `Env::reduce_motion` is true a change is shown whole in the next
  frame, and no frame follows. Turning it on during a motion ends that motion.
- **Duration.** `duration_ms(u32)`; 0 changes at once. `DEFAULT_MOTION_MS` is 300 ms, Compose's
  default for a `tween()`: a `cross_fade` takes it, and so does an `animated_show` or an
  `animated_size` whose `easing` is set and `duration_ms` is not. One that sets neither runs a
  spring (below).
- **The end is read from the screen.** A child is disposed when its fade and its height have
  reached 0, not when a timer fires: a frame moves an animation by 64 ms at most, so after a
  stalled frame a motion goes on from where it was.
- **Colours.** They use no theme and paint nothing of their own, so they look the same in every
  look.
- **Blending.** Each child is blended on its own: `Visual::opacity` multiplies into each colour
  the child draws. Parts of one child that overlap show through each other while it fades, where
  Compose fades a child as one layer.

### The defaults are Compose's

The defaults match Compose 1.11.4 (`androidx.compose.animation`, read from its sources):

| | Compose | Here |
| --- | --- | --- |
| Cross-fade | `Crossfade`: `tween()`, 300 ms along `FastOutSlowInEasing`, cubic-bezier(0.4, 0, 0.2, 1) | The same: `DEFAULT_MOTION_MS` and `Easing::FastOutSlowIn` |
| Show and hide, opacity | `fadeIn` and `fadeOut`: `spring(stiffness = Spring.StiffnessMediumLow)`, which is stiffness 400, no bounce, ending 0.01 from the target, about 332 ms from rest | The same spring (`SpringConfig::new(400.0, 1.0)`), ended by the helper at 0.01 from the target, where core's own spring also waits for a speed under 0.01 per second, about 150 ms later |
| Show and hide, size | On by default, clipped, on the same spring, ending 1 px from the target. In a `Column` the height, the bottom edge first (`expandVertically`, `shrinkVertically`); in a `Row` the width, the end edge first; elsewhere both, from the bottom end corner (`expandIn`, `shrinkOut`) | The same as in a `Column`, wherever the view is: the helper does not know its parent. In a row the width is there at once |
| Size of a box | `animateContentSize`: the same spring, 1 px, width and height, from the top start corner, always clipped | The same: `animated_size` |
| The moving size of a box and its parent | Held to the parent's limits in each frame | The child is held to the limits there were at rest, or when the motion started; the box is not held, so it can be larger than its parent on the way (a window that got narrower) |
| Sizes | Whole pixels | Parts of a dp, as everywhere in the framework's layout |
| A change during a motion | A spring goes on from its position and keeps its speed | The springs of a show and hide and of a size do. A tween (a cross-fade's, or one the app sets) starts a new run from the value, at speed 0 |
| A third key in a cross-fade | Every child stays until its own fade ends | At most 2 children: see below |

An app's own `duration_ms` or `easing` makes a show and hide, or a size, a tween.

A spring that was turned round can pass its target at speed and come back. It ends when it gets no
farther than its end distance (0.01, or 1 px) from the target any more, not when a frame shows it
there on its way past.

### A child that is leaving

The child that leaves is whole until its motion ends, as in Compose's `AnimatedVisibility` and
`Crossfade`:

| | While it leaves | At the end |
| --- | --- | --- |
| Taps | It takes them on the part that shows, wherever nothing is drawn over it | Gone |
| Keyboard focus | It keeps it, and Tab reaches it | `Env::focus` is `None` |
| Accessibility tree | Its nodes stay, and actions on them run, until its opacity is 0 | Its nodes are gone |

So a handler that must not run twice checks its own state: a "Delete" button that hides its row
can be tapped again on its way out. Opacity does not stop input in the framework
(`Visual::opacity`), and the helpers add no rule of their own.

In the first frame of a fade in the opacity is 0, and core leaves an element at opacity 0 out of
the accessibility tree, so the new child's nodes come with the next frame.

## `animated_show`

```rust
pub fn animated_show<V: View + 'static>(
    cond: impl Fn() -> bool + 'static,
    make: impl Fn() -> V + 'static,
) -> AnimatedShow
```

It builds `make`'s child when `cond` turns true, fades it in and grows its height from 0; when
`cond` turns false it fades the child out, shrinks its height to 0, then disposes it.
`framebind_widgets::show_when` is the same with no motion: it disposes the child at once.

```rust
animated_show(move || open.get(), move || details(item))
```

| Option | Meaning | Default |
| --- | --- | --- |
| `fade(bool)` | Whether the opacity moves. With this and `expand` false, nothing moves and the child is shown and gone at once | true |
| `expand(bool)` | Whether the height moves: from 0 to the child's, and back to 0 | true |
| `duration_ms(u32)` | Makes the motion a tween of this many ms instead of the spring; 0 changes at once | none: the spring |
| `easing(Easing)` | Makes the motion a tween along this curve, in both directions, instead of the spring | none: the spring; as a tween `Easing::FastOutSlowIn` and `DEFAULT_MOTION_MS` |

- A child that is there when the view is built does not move.
- `cond` runs in a memo, so only a change of its answer starts a motion. A signal that `make`
  reads while it builds does not rebuild the child.
- When `cond` turns true during an exit, the same child comes back from where it is.
  `make` does not run again. On the spring it goes on with the speed it had; a tween runs its
  whole duration again.
- With no child the view is out of its parent's flow and has no size, so a column's gap does not
  count it. While the child is there the view is a plain column around it, and a `grow` the
  child asks for stops at that column.
- While its height moves, the child is laid out at its whole height with its bottom edge at the
  bottom of the view, so that edge shows first, and the view clips it to the part that shows.
  What is clipped takes no taps. Each frame of the motion lays out again. With a gap in the
  parent, the gap itself comes and goes at once.
- A child that changes its height on the way in moves the target. At rest the view's height is
  the child's own and follows it at once; put an `animated_size` in it for motion there.
- A child with no height in the flow, an absolutely placed badge for example, has nothing to
  grow: it is there whole from its first frame to its last, not clipped, and fades.
- In a parent that is too low the child is shrunk to fit only once it is whole, as it is with no
  helper. It comes in at its own height, and takes the lower one when it has arrived. It leaves at
  the height it had.
- The height ends 1 px from its target and the fade 0.01 from its own, so with the spring they end
  in different frames (about 390 ms for 100 dp, and 330 ms), and the child goes with the later
  one, as in Compose.

## `cross_fade`

```rust
pub fn cross_fade<K, V>(
    key: impl Fn() -> K + 'static,
    make: impl Fn(K) -> V + 'static,
) -> CrossFade
where
    K: Eq + Hash + Clone + 'static,
    V: View + 'static,
```

It shows `make(key)`'s child for the current key. On a new key the old child fades out while the
new one fades in over it.

```rust
cross_fade(move || tab.get(), |tab| tab_page(tab)).duration_ms(200)
```

| Option | Meaning | Default |
| --- | --- | --- |
| `duration_ms(u32)` | How long a fade takes | `DEFAULT_MOTION_MS` (300) |

The curve is `Easing::FastOutSlowIn`, Compose's.

- The first child is there at once. An equal key builds nothing and asks for no frame.
- A key that comes back while its child is fading out fades that child back in, from where it
  is, and the child keeps its place in the box: the layers lie in the order their keys came, so
  a returning child does not jump over the other one. The other child, which now fades out,
  stays on top and takes the taps that both cover, as in Compose.
- At most `MAX_CROSS_FADE_CHILDREN` (2) children are there at once. A third key during a fade
  disposes the one that was fading out at once, and the one that was fading in fades out from
  where it is. When nothing of the one fading in was drawn yet (the key changed twice before a
  frame), that one goes instead and the one fading out stays, so the box is not blank.
- Both children start at the top start corner of one box. While both are there the box is at
  least as wide and as high as the old child was when the key changed; when the fade ends the box
  takes the new child's size at once. The old child keeps the size it had, so its text does not
  wrap again.
- In a fade that nothing interrupts the two opacities add up to 1, each child blended on its
  own, so what lies under the box shows through a little in the middle of a fade, as in
  Compose's `Crossfade`.
- The newer child lies over the older one, so where both have a button the newer one is tapped.

## `animated_size`

```rust
pub fn animated_size(child: impl View + 'static) -> AnimatedSize
```

It shows `child` in a box that moves to the child's size when that changes, so what lies next to it
moves along instead of jumping. It is Compose's `animateContentSize`.

```rust
animated_size(text(move || note.get())).spring(SpringConfig::BOUNCY)
```

| Option | Meaning | Default |
| --- | --- | --- |
| `duration_ms(u32)` | Makes the motion a tween of this many ms; 0 changes at once | none: the spring |
| `easing(Easing)` | Makes the motion a tween along this curve | none: the spring; as a tween `Easing::FastOutSlowIn` and `DEFAULT_MOTION_MS` |
| `spring(SpringConfig)` | Makes the motion this spring, in place of the default one and of a tween set before | stiffness 400, no bounce |

- The child is laid out at its new size in the frame that changes it, from the top start corner.
  The box clips it, at rest too: a shadow the child casts outside its own box is cut, as with
  Compose's `clipToBounds`. What is clipped takes no taps.
- The first layout takes the size at once, also when it is 0 by 0.
- Width and height move at the same time, each on its own spring or tween. In a column that
  stretches its children the width is the column's, so it moves only when the column's does.
- A change on the way goes on from the size on screen. The frame that lays the changed child out
  has taken its step towards the old size before.
- While the width moves, the child keeps the width it has without the helper. One whose width is
  its content's is followed at once when it changes again, also when it gets too long for its
  parent and wraps. One whose width its parent decides (a text that wraps already, a child that
  fills the column) is held at that width until the box gets there, and a new width found then
  moves the box on.
- The box is as high as the child: a row that stretches its children does not stretch it, a
  `grow` the child asks for stops at it, and the child is not shrunk to fit a parent that is too
  low.
- It has no accessibility node of its own.
- Limits of the parent that change during a motion of the width reach the child when the box
  arrives.
- A box in a box, and an `animated_show` in one, work: the outer box follows the inner one's size
  as it moves.
- Sizes less than 0.01 dp apart are one size: a row that turns its content's width into its own
  and back changes it by rounding, and that starts no motion.

## What a frame costs

A moving value writes its signal through the runtime, which touches the heap
([architecture.md](../architecture.md), section 8), so a frame of a motion costs what the same
tween bound by hand costs, plus 4 operations for each check a helper makes: whether a child that
is leaving has gone, whether one that grows is whole, and for each spring whether it has ended.
The counts of a moving frame, with the child's own content at rest:

| Motion | By hand | In | Out |
| --- | --- | --- | --- |
| `animated_show` on the spring (the default) | 42 | 54 | 54 |
| `animated_show` on the spring, `expand(false)` | 12 | 16 | 20 |
| `animated_show` as a tween | 42 | 46 | 46 |
| `animated_show` as a tween, `expand(false)` | 12 | 12 | 16 |
| `cross_fade` (two opacities) | 20 | 24, both children in one frame | |
| `animated_size`, the height, on the spring (the default) | 30 | 34 | 34 |
| `animated_size`, the height, as a tween | 30 | 30 | 30 |
| `animated_size`, both sides, as a tween | 46 | 62 | 62 |

A width adds the layout of the boxes that keep the child's width its own while the box's moves.

The first and the last frame of a motion also build, place or dispose the child. A moving frame
lays out once. The first frame of a new width lays out twice, or three times when the parent
decides that width, and a content that gets wider on the way three times in that frame. Three are
all the rounds core has. An outer box with a shorter motion than the one inside it arrives first
and then follows a growing width, with three layouts in each of those frames; one with the same
motion, or a longer one, travels along with one layout a frame. At rest a frame costs 0 and lays
out nothing. `crates/framebind-motion/src/tests/heap.rs` pins every count.
