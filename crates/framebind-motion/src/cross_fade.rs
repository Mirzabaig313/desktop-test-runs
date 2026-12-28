//! [`cross_fade`].

use std::cell::Cell;
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use framebind_core::{
    Animated, BuildCx, Dimension, Easing, ElementId, LayoutStyle, Memo, Position, Signal, Tween,
    View, Visual, effect, memo, signal, untrack,
};

use crate::DEFAULT_MOTION_MS;
use crate::progress::{Motion, progress};

/// The most children a cross-fade holds at once. A new key that comes while both are there drops
/// the one fading out, or the one fading in if it was never drawn.
pub const MAX_CROSS_FADE_CHILDREN: usize = 2;

/// Builds the stack. Boxed so that [`CrossFade`] names no key type.
type BuildStack = dyn FnOnce(&mut BuildCx, Motion) -> ElementId;

/// Shows one keyed child at a time. Made by [`cross_fade`].
#[must_use]
pub struct CrossFade {
    build: Box<BuildStack>,
    duration_ms: u32,
}

impl fmt::Debug for CrossFade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CrossFade").finish_non_exhaustive()
    }
}

/// Shows the child `make(key)` for the current `key`. On a new key the old child fades out while
/// the new one fades in over it. The first child appears at once. The fade is Compose's `tween()`:
/// [`DEFAULT_MOTION_MS`] along [`Easing::FastOutSlowIn`].
///
/// `key` runs in a memo, so an equal key rebuilds nothing. Signals that `make` reads while it
/// builds do not rebuild the child. The old child is disposed when its fade ends. If its key comes
/// back before that, the same child fades back in. A third key during a fade disposes one child at
/// once, see [`MAX_CROSS_FADE_CHILDREN`].
///
/// **A child that is fading out is still there.** As in Compose's `Crossfade`, it takes the taps
/// the new child does not cover, keeps the keyboard focus and stays in the accessibility tree until
/// the fade ends.
///
/// Both children start at the top start corner of one box, the newer one on top. A child that comes
/// back keeps its place in that order. During a fade the box is at least as large as the old child
/// was. A `grow` of a child stops at the box.
///
/// Unlike in Compose, a child does not fade as one layer: its overlapping parts show through each
/// other.
///
/// With [`Env::reduce_motion`](framebind_core::Env::reduce_motion) the new child replaces the old
/// one at once.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, Signal, View};
/// use framebind_motion::cross_fade;
///
/// fn page(tab: Signal<u8>) -> impl View {
///     let body = |_tab: u8| |cx: &mut BuildCx| -> ElementId { cx.element() };
///     cross_fade(move || tab.get(), body).duration_ms(200)
/// }
/// ```
pub fn cross_fade<K, V>(key: impl Fn() -> K + 'static, make: impl Fn(K) -> V + 'static) -> CrossFade
where
    K: Eq + Hash + Clone + 'static,
    V: View + 'static,
{
    CrossFade {
        build: Box::new(move |cx, motion| build_stack(cx, motion, key, make)),
        duration_ms: DEFAULT_MOTION_MS,
    }
}

impl CrossFade {
    /// Sets the length of a fade in ms, [`DEFAULT_MOTION_MS`] by default. 0 changes at once.
    pub fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.duration_ms = duration_ms;
        self
    }
}

impl View for CrossFade {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let motion = Tween::new(self.duration_ms, Easing::FastOutSlowIn);
        (self.build)(cx, Motion::Tween(motion))
    }
}

/// One child of the stack.
struct Layer<K> {
    key: K,
    /// Fading out. Exactly one layer is not leaving: the current one.
    leaving: bool,
    /// The size it had when it started to leave.
    size_at_exit: (f32, f32),
    /// Its fade, once built.
    opacity: Cell<Option<Animated>>,
}

impl<K> Layer<K> {
    fn new(key: K) -> Layer<K> {
        Layer {
            key,
            leaving: false,
            size_at_exit: (0.0, 0.0),
            opacity: Cell::new(None),
        }
    }

    /// Whether nothing of it was drawn yet.
    fn never_showed(&self) -> bool {
        self.opacity
            .get()
            .is_none_or(|opacity| opacity.get_untracked() <= 0.0)
    }
}

/// The children in the order their keys came.
type Layers<K> = Signal<Vec<Layer<K>>>;

fn build_stack<K, V>(
    cx: &mut BuildCx,
    motion: Motion,
    key: impl Fn() -> K + 'static,
    make: impl Fn(K) -> V + 'static,
) -> ElementId
where
    K: Eq + Hash + Clone + 'static,
    V: View + 'static,
{
    let current = memo(key);
    let layers: Layers<K> = signal(vec![Layer::new(current.get_untracked())]);
    // The current child's size as last laid out, kept by `keep_size`.
    let current_size = Rc::new(Cell::new((0.0, 0.0)));
    let size = Rc::clone(&current_size);
    effect(move || {
        let key = current.get();
        if !untrack(|| is_current(layers, &key)) {
            layers.update(|layers| make_current(layers, key, size.get()));
        }
    });

    let stack = cx.element();
    cx.bind_layout(stack, move || layers.with(|layers| stack_layout(layers)));
    let first = Cell::new(true);
    cx.bind_keyed_children(
        stack,
        move || layers.with(|layers| layers.iter().map(|layer| layer.key.clone()).collect()),
        move |cx, key| {
            let fades_in = !first.replace(false);
            let layer = build_layer(cx, layers, key, (motion, fades_in), &current_size);
            let child = make(key.clone()).build(cx);
            cx.set_children(layer, &[child]);
            layer
        },
    );
    stack
}

fn is_current<K: PartialEq>(layers: Layers<K>, key: &K) -> bool {
    layers.with(|layers| {
        layers
            .iter()
            .any(|layer| layer.key == *key && !layer.leaving)
    })
}

/// Makes `key` the current one. The layer that was current, laid out at `size`, starts to leave. A
/// returning key keeps its place, so that the paint order and the target of a tap do not change.
fn make_current<K: PartialEq>(layers: &mut Vec<Layer<K>>, key: K, size: (f32, f32)) {
    let returning = layers.iter().position(|layer| layer.key == key);
    if returning.is_none() {
        make_room(layers);
    }
    for layer in layers.iter_mut().filter(|layer| !layer.leaving) {
        layer.leaving = true;
        layer.size_at_exit = size;
    }
    match returning {
        Some(at) => layers[at].leaving = false,
        None => layers.push(Layer::new(key)),
    }
}

/// Makes room for one more layer. Drops the current one if it was never drawn, since keeping it
/// would leave the box blank. Otherwise drops the oldest one leaving.
fn make_room<K>(layers: &mut Vec<Layer<K>>) {
    while layers.len() >= MAX_CROSS_FADE_CHILDREN {
        let victim = match layers.iter().position(|layer| !layer.leaving) {
            Some(current) if layers[current].never_showed() => current,
            _ => layers.iter().position(|layer| layer.leaving).unwrap_or(0),
        };
        layers.remove(victim);
    }
}

/// The current child is in the flow and sizes the box. The ones leaving are not, and set its
/// minimum size.
fn stack_layout<K>(layers: &[Layer<K>]) -> LayoutStyle {
    let (width, height) = layers
        .iter()
        .filter(|layer| layer.leaving)
        .fold((0.0_f32, 0.0_f32), |(w, h), layer| {
            (w.max(layer.size_at_exit.0), h.max(layer.size_at_exit.1))
        });
    LayoutStyle {
        min_width: Dimension::Dp(width),
        min_height: Dimension::Dp(height),
        ..LayoutStyle::default()
    }
}

/// Builds the box of one child with its fade. It fades in from 0 when `fades_in`.
fn build_layer<K: Eq + Clone + 'static>(
    cx: &mut BuildCx,
    layers: Layers<K>,
    key: &K,
    (motion, fades_in): (Motion, bool),
    current_size: &Rc<Cell<(f32, f32)>>,
) -> ElementId {
    let own = key.clone();
    let current = memo(move || is_current(layers, &own));
    let reduce_motion = cx.env().reduce_motion;
    let opacity = progress(current, motion, reduce_motion);
    if fades_in && !reduce_motion.get_untracked() {
        opacity.set_position(0.0);
    }
    untrack(|| {
        layers.with(|layers| {
            if let Some(layer) = layers.iter().find(|layer| layer.key == *key) {
                layer.opacity.set(Some(opacity));
            }
        });
    });

    let layer = cx.element();
    cx.bind_visual(layer, move || Visual::default().opacity(opacity.get()));
    let own = key.clone();
    cx.bind_layout(layer, move || {
        layers.with(|layers| layer_layout(layers, &own))
    });
    keep_size(cx, layer, current, Rc::clone(current_size));
    remove_once_faded(layers, key.clone(), current, opacity);
    layer
}

/// A leaving layer keeps the size it had, so its content does not wrap again when the stack
/// changes.
fn layer_layout<K: PartialEq>(layers: &[Layer<K>], key: &K) -> LayoutStyle {
    let Some(layer) = layers
        .iter()
        .find(|layer| layer.key == *key && layer.leaving)
    else {
        return LayoutStyle::default();
    };
    LayoutStyle {
        position: Position::Absolute,
        width: Dimension::Dp(layer.size_at_exit.0),
        height: Dimension::Dp(layer.size_at_exit.1),
        ..LayoutStyle::default()
    }
}

/// Keeps the size of `layer` in `size` while it is the current one.
fn keep_size(cx: &mut BuildCx, layer: ElementId, current: Memo<bool>, size: Rc<Cell<(f32, f32)>>) {
    let frame = cx.frame_signal(layer);
    effect(move || {
        if current.get() {
            let frame = frame.get();
            size.set((frame.w, frame.h));
        }
    });
}

/// Removes and so disposes the layer of `key` once it has faded out. It checks the opacity instead
/// of using a timer, which would cut the fade after a stalled frame.
fn remove_once_faded<K: PartialEq + 'static>(
    layers: Layers<K>,
    key: K,
    current: Memo<bool>,
    opacity: Animated,
) {
    effect(move || {
        if !current.get() && opacity.get() <= 0.0 {
            layers.update(|layers| layers.retain(|layer| layer.key != key));
        }
    });
}
