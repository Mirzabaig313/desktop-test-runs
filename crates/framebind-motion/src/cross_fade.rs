//! One keyed child at a time, the old one fading out as the new one fades in.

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

/// The most children a cross-fade holds at once: the one fading in and the one fading out. A
/// key that comes while both are there disposes one at once: the one that was fading out, or the
/// one that was fading in when nothing of it was drawn yet (a key that changed twice before a
/// frame).
pub const MAX_CROSS_FADE_CHILDREN: usize = 2;

/// Builds the stack with the fade's tween. It holds the app's closures, so that [`CrossFade`]
/// names no key type.
type BuildStack = dyn FnOnce(&mut BuildCx, Motion) -> ElementId;

/// One child at a time, with a fade between two: see [`cross_fade`].
#[must_use]
pub struct CrossFade {
    build: Box<BuildStack>,
    duration_ms: u32,
}

/// The name alone: the rest is the app's closures.
impl fmt::Debug for CrossFade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CrossFade").finish_non_exhaustive()
    }
}

/// A view that shows `make(key)`'s child for the current `key`, and on a new key fades the old
/// child out while the new one fades in over it. The first child is there at once. The fade is
/// Compose's `tween()`: 300 ms ([`DEFAULT_MOTION_MS`]) along `FastOutSlowInEasing`.
///
/// `key` runs in a memo: it follows every signal it reads, and a read that gives an equal key
/// rebuilds nothing. Each child is built once per stay: a signal that `make` reads while it
/// builds does not rebuild it. The old child is disposed, with its bindings, handlers and
/// tickers, when its fade has ended. When its key comes back before that, the same child fades
/// back in, and keeps its place in the box. A third key during a fade disposes a child at once
/// ([`MAX_CROSS_FADE_CHILDREN`]): the one that was fading out.
///
/// Both children lie in one box, each at its top start corner, in the order their keys came, so
/// the newer one is on top. A child that comes back keeps its place, as in Compose: it does not
/// jump over the other one, which stays on top and takes the taps both cover. While both are
/// there the box is at least as wide and as high as the old child was; after that it is the
/// size of the one that stays. A `grow` a child asks for stops at that box.
///
/// Each child is blended on its own, so parts of one child that overlap show through each other
/// while it fades; Compose fades a child as one layer.
///
/// **A child that is fading out is still there.** As in Compose's `Crossfade`, it takes the taps
/// that the new child does not cover, keeps the keyboard focus and stays in the accessibility
/// tree until it is disposed at the end of the fade.
///
/// It asks for frames only while it fades. With
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) the new child replaces the old one
/// at once.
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
    /// How long a fade takes, in ms; [`DEFAULT_MOTION_MS`] (300) by default, and 0 changes at
    /// once.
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
    /// A newer key has come, so it fades out. Exactly one layer is not leaving: the current one.
    leaving: bool,
    /// The width and height it was laid out with when it started to leave; not read before.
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

    /// Whether nothing of it was drawn yet: it is not built, or still at opacity 0.
    fn never_showed(&self) -> bool {
        self.opacity
            .get()
            .is_none_or(|opacity| opacity.get_untracked() <= 0.0)
    }
}

/// The children there are, in the order their keys came; the one that is not leaving is the
/// current one. A key that comes back keeps its place.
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
    // The current child's size as last laid out, kept by that child (`build_layer`).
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

/// Makes `key` the current one: the layer that was current, laid out at `size`, starts to leave.
/// A key that is still leaving comes back with its layer, in its place, so nothing is repainted
/// over another and a tap reaches the same layer as before. A new key's layer goes on top.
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

/// Drops layers until one more fits under [`MAX_CROSS_FADE_CHILDREN`]: the current layer when
/// nothing of it was drawn (a key that changed twice before a frame, which would leave the box
/// blank), otherwise the oldest of the ones leaving.
fn make_room<K>(layers: &mut Vec<Layer<K>>) {
    while layers.len() >= MAX_CROSS_FADE_CHILDREN {
        let victim = match layers.iter().position(|layer| !layer.leaving) {
            Some(current) if layers[current].never_showed() => current,
            _ => layers.iter().position(|layer| layer.leaving).unwrap_or(0),
        };
        layers.remove(victim);
    }
}

/// The box around the children: the current one is in its flow and gives it its size, and the
/// ones leaving, which are not, give it the least it may be.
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

/// The box of one child, with its fade: in from 0 when `fades_in`, out once its key is not the
/// current one, and off `layers` when nothing of it shows.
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

/// The current layer in the stack's flow; a leaving one over it, at the size it had, so its
/// content does not wrap again when the stack's width changes under it.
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

/// Keeps `layer`'s laid-out size in `size` while it is the current one.
fn keep_size(cx: &mut BuildCx, layer: ElementId, current: Memo<bool>, size: Rc<Cell<(f32, f32)>>) {
    let frame = cx.frame_signal(layer);
    effect(move || {
        if current.get() {
            let frame = frame.get();
            size.set((frame.w, frame.h));
        }
    });
}

/// Takes `key` off `layers` once its layer has faded out, which disposes the layer. It goes by
/// the opacity on screen, not by a timer, so a stalled frame does not cut the fade.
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
