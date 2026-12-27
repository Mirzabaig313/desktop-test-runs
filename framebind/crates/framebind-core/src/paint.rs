//! Paint: walks the element tree in order and fills a [`Scene`].
//!
//! Layout is in dp; everything pushed to the scene is multiplied by the viewport scale. Nothing
//! is rounded here (glyph placement snaps to pixels inside `framebind-text`). Primitives are pushed in
//! paint order; the scene starts a new layer wherever that order needs one.
//!
//! An element's [`Transform`](crate::Transform) maps its children: each step of the walk carries
//! `zoom`, the factor its element's layout lengths are drawn larger or smaller by, and `origin`,
//! where its parent's content origin is drawn. Boxes, positions and clips are kept in dp as
//! drawn; a length of the element's own (a radius, a border, a blur, padding) is multiplied by
//! `zoom`. At a zoom of exactly 1 every product is by 1.0, which changes no bit, so a tree
//! with no scale is painted as it always was.

use std::rc::Rc;

use framebind_layout::{Edges, LayoutFrame};
use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Picture, Quad, Scene, Shadow, shadow_spread};
use framebind_text::hash::FxHashSet;
use framebind_text::{TextLayout, TextPainter};

use crate::canvas::{Canvas, Place};
use crate::editable::{self, EditPlace};
use crate::element::{Element, ElementId, TextAdjust, TextContent, Tree};
use crate::glass_secrets::SecretRects;
use crate::icon::{self, IconContent};
use crate::image::cache::{Drawn as Found, ImageCache, ask_for};
use crate::style::{
    FOCUS_RING_OFFSET_DP, FOCUS_RING_WIDTH_DP, GlassStyle, MAX_FOCUS_RING_DP, PlainVisual,
    Transform, clamped_edges, compose_darken, darken, fade, length, offset, opacity,
};
use crate::view::{ImageContent, ImageFit, ImageState, fit_picture};
use crate::warnings::Warnings;

#[cfg(doc)]
use crate::style::Visual;

const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);

/// The visible part of an element's painted box in dp (absolute, clipped by its clipping
/// ancestors), for hit testing, and where its border box was painted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub id: ElementId,
    /// The border box's top-left in absolute dp as drawn, unclipped, with the ancestors'
    /// transforms (see [`Placement`]).
    pub origin: (f32, f32),
    /// The factor the element's layout lengths are drawn larger or smaller by (1: not scaled).
    pub zoom: f32,
    /// The part of the drawn box inside its clipping ancestors: x, y, width, height, in dp as
    /// drawn.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The drawn box grown by the element's hit outset and clipped by the same ancestors, as
    /// x, y, width, height in dp as drawn. `None` when the element has no outset or no visible
    /// part of its box: an element shown only by its shadow gets no extra tap area.
    pub outset: Option<Box4>,
}

impl Hit {
    /// Whether the point is in the part of the drawn box that shows.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        in_box((self.x, self.y, self.w, self.h), x, y)
    }

    /// Whether the point is in the grown box.
    pub fn reaches(&self, x: f32, y: f32) -> bool {
        self.outset.is_some_and(|b| in_box(b, x, y))
    }

    /// The squared distance in dp from the point to the part of the drawn box that shows; 0
    /// inside it.
    pub fn distance_squared(&self, x: f32, y: f32) -> f32 {
        let dx = (self.x - x).max(x - (self.x + self.w)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.h)).max(0.0);
        dx * dx + dy * dy
    }

    /// Where the element's border box was painted.
    pub fn placement(&self) -> Placement {
        Placement {
            origin: self.origin,
            zoom: self.zoom,
        }
    }
}

/// Where an element's border box was painted: its top-left in absolute dp as drawn and the zoom
/// it is drawn at. A point's place on the element, in the element's own dp as laid out, is the
/// point's distance from the origin divided by the zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub origin: (f32, f32),
    pub zoom: f32,
}

impl Placement {
    /// `at` (absolute dp as drawn) in the element's own dp. At a zoom of exactly 1 this is
    /// `at - origin`, bit for bit.
    pub fn local(&self, at: (f32, f32)) -> (f32, f32) {
        (
            (at.0 - self.origin.0) / self.zoom,
            (at.1 - self.origin.1) / self.zoom,
        )
    }
}

/// An axis-aligned box in dp: `(x, y, w, h)`.
type Box4 = (f32, f32, f32, f32);

/// Whether `(x, y)` is in `b`, its right and bottom edges excluded.
fn in_box((bx, by, bw, bh): Box4, x: f32, y: f32) -> bool {
    x >= bx && x < bx + bw && y >= by && y < by + bh
}

/// `a ∩ b`; an empty result has a zero (never negative) size.
fn intersect(a: Box4, b: Box4) -> Box4 {
    let x = a.0.max(b.0);
    let y = a.1.max(b.1);
    let r = (a.0 + a.2).min(b.0 + b.2);
    let bottom = (a.1 + a.3).min(b.1 + b.3);
    (x, y, (r - x).max(0.0), (bottom - y).max(0.0))
}

/// Whether `b` shows nothing inside `clip`: no overlap with an area. A zero-size box counts
/// as inside when its point is inside (its children may still show).
pub(crate) fn outside(b: Box4, clip: Box4) -> bool {
    let w = (b.0 + b.2).min(clip.0 + clip.2) - b.0.max(clip.0);
    let h = (b.1 + b.3).min(clip.1 + clip.3) - b.1.max(clip.1);
    w < 0.0 || h < 0.0 || (w == 0.0 && b.2 > 0.0) || (h == 0.0 && b.3 > 0.0)
}

/// The hit area of an element whose visible box is `visible` (dp as drawn): the drawn box
/// grown by `outset` (dp as laid out, so scaled by `zoom`) and clipped by `clip`. `None` when
/// there is no outset or nothing of the box shows, so an element that is only scrolled away
/// has no tap area at the edge of the view.
fn grown(visible: Box4, outset: Edges, zoom: f32, clip: Option<Box4>) -> Option<Box4> {
    let reach = |side: f32| side * zoom;
    let (top, end, bottom, start) = (
        reach(outset.top),
        reach(outset.end),
        reach(outset.bottom),
        reach(outset.start),
    );
    if top + end + bottom + start <= 0.0 || visible.2 <= 0.0 || visible.3 <= 0.0 {
        return None;
    }
    let (x, y, w, h) = visible;
    // Growing the visible part and clipping again gives what growing the whole box and clipping
    // would: a side the clip cut stays at the clip.
    let wide = (x - start, y - top, w + start + end, h + top + bottom);
    Some(clip.map_or(wide, |c| intersect(wide, c)))
}

/// One element to paint.
struct Paint {
    id: ElementId,
    /// Its parent's content origin in dp as drawn (the parent's transform included).
    origin: (f32, f32),
    /// The factor its layout lengths are drawn larger or smaller by (1: not scaled).
    zoom: f32,
    /// The clip in dp (`None`: the whole surface).
    clip: Option<Box4>,
    /// The visible box of its nearest clipping scroller ([`crate::BuildCx::set_scrollable`] with
    /// [`crate::Visual::clip`]), in dp: what an on-top element below it is still clipped to.
    scroller: Option<Box4>,
    /// The inherited opacity.
    opacity: f32,
    /// The darken of its ancestors together ([`Visual::darken`]).
    darken: f32,
    /// An on-top element painted after the tree: painted now, not put off again.
    lifted: bool,
    /// An ancestor is the box of a secret ([`Element::secret_box`]): what it draws is a part of
    /// that secret, inside the box or past it.
    secret: bool,
    /// An ancestor is drawn as a solid shape ([`Tree::hide_secrets`]): this element draws nothing,
    /// and is hit and laid out as ever.
    hidden: bool,
}

/// One step of the paint walk.
enum Step {
    Paint(Paint),
    /// Leave a clipping element's subtree.
    PopClip,
}

/// The paint walk's working lists, kept by the app from one paint to the next and cleared
/// at the start of each, so a steady frame's walk touches no heap.
#[derive(Default)]
pub(crate) struct Walk {
    stack: Vec<Step>,
    /// On-top elements put off, as the walk met them.
    put_off: Vec<Paint>,
    /// The secrets painted so far, which no glass painted after them shows.
    secrets: SecretRects,
    /// The image elements whose picture's state the walk found changed, for the app to publish
    /// after the paint ([`Walk::image_changes`]).
    image_changes: Vec<ElementId>,
}

impl Walk {
    /// Gives back the room of the lists and forgets what they held, under memory pressure.
    pub(crate) fn release(&mut self) {
        self.stack = Vec::new();
        self.put_off = Vec::new();
        self.secrets.begin();
        self.image_changes = Vec::new();
    }

    /// The image elements whose state the last paint found changed: the app publishes each
    /// element's state ([`ImageContent::state`]) and empties the list, which keeps its room.
    pub(crate) fn image_changes(&mut self) -> &mut Vec<ElementId> {
        &mut self.image_changes
    }

    /// The frame of the last paint is handed over ([`SecretRects::handed_over`]).
    pub(crate) fn handed_over(&mut self) {
        self.secrets.handed_over();
    }

    /// Whether the last frame showed a secret ([`SecretRects::on_screen`]). [`Walk::release`] keeps it,
    /// as the screen still shows that frame.
    pub(crate) fn shows_secret(&self) -> bool {
        self.secrets.on_screen()
    }

    /// The room the lists keep, in entries.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.stack.capacity() + self.put_off.capacity()
    }
}

/// What the walk draws with: the text painter, and the app's image cache with the warnings its
/// draws count, for image elements.
pub(crate) struct Painters<'a> {
    pub text: &'a mut TextPainter,
    pub images: &'a mut ImageCache,
    pub warnings: &'a Warnings,
}

/// Paints the tree from its root into `scene` and fills `hits` (cleared first) with every
/// painted element's visible box, in paint order. `walk` holds the walk's working lists
/// between paints, so neither they nor `hits` allocate once they have the room. Elements
/// wholly outside the current clip are skipped with their subtree.
///
/// An [on-top](crate::BuildCx::set_on_top) element is put off when the walk meets it, with its
/// origin and inherited opacity but none of its ancestors' darken, and painted with its subtree
/// after the tree, in the order
/// met, clipped only by its nearest clipping scroller (none outside one), so a field's handles
/// and menu never show over what lies outside the scroll view the field is in. One met while
/// painting another is put off after the rest.
///
/// The [focus ring](crate::Semantics::focus_ring) (`Tree::ring`) is painted after the walk
/// its element is in: the main walk's end for most, so no later sibling covers it while the
/// on-top layers still do, or the very end for an on-top element. It keeps the clip its
/// element had, within the `surface` (its size in dp) (see [`push_ring`]), and is not darkened.
///
/// Before an element pushes anything the walk sets the scene's darken to the element's
/// ([`Visual::darken`] composed with its ancestors'), so every primitive it and its subtree push
/// is darkened by [`Scene::set_darken`]; the walk leaves the scene at 0.
///
/// Each secret painted is noted, and a [glass](Visual::glass) element whose blur or lens could
/// show one painted before it draws its fallback ([`SecretRects`]).
///
/// `clear` is the colour the frame's surface is cleared to ([`clear_color`]): the scene is
/// told it first, and drops a background quad in it that has nothing under it
/// ([`Scene::set_clear_color`]).
///
/// While secrets are hidden (`Tree::hide_secrets`) a solid shape is drawn in place of each one
/// ([`hides`]), so no glass and no kept backdrop can hold one either.
///
/// The walk itself is the same either way: hits, the ring and
/// every element's paint are unchanged.
pub(crate) fn paint(
    tree: &mut Tree,
    painters: Painters<'_>,
    scene: &mut Scene,
    surface: (f32, f32),
    clear: Rgba,
    walk: &mut Walk,
    hits: &mut Vec<Hit>,
) {
    scene.set_clear_color(clear);
    scene.set_darken(0.0);
    let adjust = tree.text_adjust();
    let Tree {
        elements,
        layout,
        root,
        scale,
        ring,
        hide_secrets,
        unpainted,
        ..
    } = tree;
    let s = *scale;
    let Walk {
        stack,
        put_off,
        secrets,
        image_changes,
    } = walk;
    secrets.begin();
    start_walk(hits, unpainted, stack, put_off, *root);
    let Painters {
        text,
        images,
        warnings,
    } = painters;
    let mut cx = Painting {
        scene,
        text,
        images,
        warnings,
        image_changes,
        hits,
        stack,
        secrets,
        ring: *ring,
        ring_at: None,
        scene_darken: 0.0,
        scale: s,
        adjust,
        surface,
        hide_secrets: *hide_secrets,
        solid: solid_for(clear),
    };
    let mut next_put_off = 0;
    loop {
        let Some(step) = cx.stack.pop() else {
            if cx.resume_put_off(put_off, &mut next_put_off) {
                continue;
            }
            break;
        };
        // The only other step: leave a clipping element's subtree.
        let Step::Paint(p) = step else {
            cx.scene.pop_clip();
            continue;
        };
        let Some(element) = elements.get_mut(p.id) else {
            continue;
        };
        if element.on_top && !p.lifted {
            // Painted after the tree, so no ancestor's darken reaches it.
            put_off.push(if element.covers_window {
                at_window(&p, layout.frame(element.node))
            } else {
                Paint { darken: 0.0, ..p }
            });
            continue;
        }
        let f = layout.frame(element.node);
        let ((ox, oy), z) = (p.origin, p.zoom);
        let drawn = Drawn {
            own: (ox + z * f.x, oy + z * f.y, z * f.w, z * f.h),
            size: (f.w, f.h),
            zoom: z,
        };
        cx.paint_element(element, &p, drawn);
    }
    cx.push_ring_now();
    cx.set_darken(0.0);
    cx.secrets.end();
}

/// `p`, an element that covers the window laid out at `frame` in its parent, to paint from the
/// window's corner at its laid-out size, with no clip.
fn at_window(p: &Paint, frame: LayoutFrame) -> Paint {
    Paint {
        // Its frame's place is added to this.
        origin: (-frame.x, -frame.y),
        zoom: 1.0,
        clip: None,
        scroller: None,
        darken: 0.0,
        ..*p
    }
}

/// Readies the walk's lists for a paint from `root`: `hits` and the lists emptied, what was
/// new before marked as painted, and the root on the stack.
fn start_walk(
    hits: &mut Vec<Hit>,
    unpainted: &mut FxHashSet<ElementId>,
    stack: &mut Vec<Step>,
    put_off: &mut Vec<Paint>,
    root: Option<ElementId>,
) {
    hits.clear();
    // What this paint shows is no longer new (see `Tree::unpainted`). A fresh set rather than
    // `clear`, so the first build's capacity is not kept for good, and a paint that made
    // nothing new costs nothing here.
    if !unpainted.is_empty() {
        *unpainted = FxHashSet::default();
    }
    // Left empty by the last walk unless it unwound (a canvas callback panicked).
    stack.clear();
    put_off.clear();
    stack.extend(root.iter().map(|&id| {
        Step::Paint(Paint {
            id,
            origin: (0.0, 0.0),
            zoom: 1.0,
            clip: None,
            scroller: None,
            opacity: 1.0,
            darken: 0.0,
            lifted: false,
            secret: false,
            hidden: false,
        })
    }));
}

/// Whether an element whose box is `own` (dp as drawn), drawn at `zoom`, with the visual `v` and
/// the glass `glass`,
/// shows nothing inside `clip`: culled with its subtree.
fn culled(
    v: &PlainVisual,
    glass: Option<&GlassStyle>,
    own: Box4,
    zoom: f32,
    clip: Option<Box4>,
) -> bool {
    let (x, y, w, h) = own;
    // The shadows reach past the box (as far as the scene draws them): cull by what the element
    // can draw.
    let reach = v.shadow.map_or(0.0, |sh| {
        shadow_spread(length(sh.blur) * zoom) + offset(sh.dy).abs() * zoom
    });
    let reach = reach.max(glass.map_or(0.0, |g| g.dark_reach_dp() * zoom));
    let drawn = (x - reach, y - reach, w + 2.0 * reach, h + 2.0 * reach);
    clip.is_some_and(|c| outside(drawn, c))
}

/// Where an element is drawn: its border box in dp as drawn, its size in dp as laid out (what
/// its text and canvas are made for), and the zoom between the two.
#[derive(Clone, Copy)]
struct Drawn {
    own: Box4,
    size: (f32, f32),
    zoom: f32,
}

/// What the element being painted is drawn with, beside its box in dp: the part of the box
/// inside its clip (dp), the box in physical px, its opacity and darken with its ancestors',
/// where it is drawn, and whether it is a secret's.
struct PaintedBox {
    visible: Box4,
    bounds: Rect,
    op: f32,
    darken: f32,
    drawn: Drawn,
    /// The element or an ancestor of it is the box of a secret.
    secret: bool,
    /// Its children draw nothing: it or an ancestor of it is a solid shape.
    hidden: bool,
}

/// What the walk holds while it paints the tree: the scene and the text painter it draws
/// with, the hit list and the stack it fills, and the values of the whole paint.
struct Painting<'a> {
    scene: &'a mut Scene,
    text: &'a mut TextPainter,
    images: &'a mut ImageCache,
    warnings: &'a Warnings,
    /// See [`Walk::image_changes`].
    image_changes: &'a mut Vec<ElementId>,
    hits: &'a mut Vec<Hit>,
    stack: &'a mut Vec<Step>,
    secrets: &'a mut SecretRects,
    /// `Tree::ring`: the element with the focus ring, and the ring's colour.
    ring: Option<(ElementId, Rgba)>,
    /// Where the ring goes, noted when its element is painted.
    ring_at: Option<Ring>,
    /// The darken last given to the scene, so it is set only when it changes.
    scene_darken: f32,
    /// `Tree::scale`: physical px per dp.
    scale: f32,
    adjust: TextAdjust,
    surface: (f32, f32),
    /// `Tree::hide_secrets`, and the colour of the shape drawn in place of a secret.
    hide_secrets: bool,
    solid: Rgba,
}

/// The colour of the shape in place of a hidden secret: the page's, `page`, moved a fifth of the way
/// to black, or to white on a dark page, so it is seen on the page of any theme. Always opaque.
fn solid_for(page: Rgba) -> Rgba {
    let Rgba(r, g, b, _) = page;
    let light = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1_275;
    let to = if light { 0 } else { 255 };
    let mixed = |c: u8| ((u16::from(c) * 4 + to) / 5) as u8;
    Rgba(mixed(r), mixed(g), mixed(b), 255)
}

/// Whether `element` is drawn as a solid shape, its descendants left out, while secrets are hidden:
/// the app marked it, it is an input of a secret that does not mask itself, or its own text is a
/// secret that is no editor's bullets.
fn hides(element: &Element) -> bool {
    element.marked_secret
        || (element.secret_box && !element.masks_itself)
        || element.text.as_ref().is_some_and(TextContent::shows_secret)
}

impl Painting<'_> {
    /// The main walk is over: pushes the next put-off element (`put_off[*next]`) to paint, the
    /// ring first when none was painted yet. False when none is left.
    fn resume_put_off(&mut self, put_off: &[Paint], next: &mut usize) -> bool {
        // The main walk is over: a ring noted by now is of an element in it, and goes now,
        // under the on-top layers that cover it.
        if *next == 0 {
            self.push_ring_now();
        }
        let (scene, stack, s) = (&mut *self.scene, &mut *self.stack, self.scale);
        // The clip stack is empty here: every `PopClip` has run.
        let Some(p) = put_off.get(*next) else {
            return false;
        };
        *next += 1;
        if let Some(c) = p.scroller {
            scene.push_clip(px_rect(c, s));
            stack.push(Step::PopClip);
        }
        stack.push(Step::Paint(Paint {
            clip: p.scroller,
            lifted: true,
            ..*p
        }));
        true
    }

    /// Paints `element`, met as `p`, in `drawn`: its hit, shadow, quad, ring note, text, icon
    /// and canvas, then its children on the stack. Nothing when it is culled.
    fn paint_element(&mut self, element: &mut Element, p: &Paint, drawn: Drawn) {
        let Paint {
            id,
            clip,
            scroller,
            opacity: inherited,
            darken: inherited_darken,
            ..
        } = *p;
        let own = drawn.own;
        let (_, _, w, h) = own;
        let v = element.visual;
        if culled(&v, element.glass.as_deref(), own, drawn.zoom, clip) {
            return;
        }
        let op = inherited * opacity(v.opacity);
        let own_darken = compose_darken(inherited_darken, darken(v.darken));
        let solid = self.hide_secrets && !p.hidden && hides(element);
        let at = PaintedBox {
            secret: p.secret || element.secret_box,
            hidden: p.hidden || solid,
            ..self.push_hit(id, drawn, clip, element.hit_outset, (op, own_darken))
        };
        // Everything this element pushes is under its darken, the scene's state until the next
        // element sets its own.
        self.set_darken(at.darken);
        if w > 0.0 && h > 0.0 && !p.hidden {
            if solid {
                self.paint_solid(v.radii, &at);
            } else {
                self.paint_box(&v, element.glass.as_deref(), &at);
            }
            self.note_ring(id, &v, clip, &at);
        }
        if at.hidden {
            self.push_children(element, &at, clip, scroller);
            return;
        }
        let text_at = element
            .text
            .as_mut()
            .and_then(|t| self.paint_text(t, element.style.padding, &at, scroller));
        if let Some(icon) = element.icon
            && w > 0.0
            && h > 0.0
        {
            self.paint_icon(&icon, element.style.padding, &at);
        }
        if let Some(image) = element.image.as_deref_mut()
            && w > 0.0
            && h > 0.0
        {
            self.paint_image(id, image, (v.radii, element.style.padding), &at);
        }
        let hidden_canvas = w > 0.0
            && h > 0.0
            && at.op > 0.0
            && (element.canvas.as_mut()).is_some_and(|canvas| self.paint_canvas(canvas, &at));
        // A solid shape is no secret, for the glass over it and for `App::shows_secret`.
        if !hidden_canvas {
            self.note_secret(element, &at, text_at, clip);
        }
        if element.children.is_empty() {
            return;
        }
        self.push_children(element, &at, clip, scroller);
    }

    /// Pushes the hit of element `id` in `drawn`, inside `clip`, and returns what it is drawn
    /// with at opacity and darken `(op, darken)`.
    fn push_hit(
        &mut self,
        id: ElementId,
        drawn: Drawn,
        clip: Option<Box4>,
        outset: Edges,
        (op, darken): (f32, f32),
    ) -> PaintedBox {
        let own = drawn.own;
        let (x, y, w, h) = own;
        let s = self.scale;
        let visible = clip.map_or(own, |c| intersect(own, c));
        self.hits.push(Hit {
            id,
            origin: (x, y),
            zoom: drawn.zoom,
            x: visible.0,
            y: visible.1,
            w: visible.2,
            h: visible.3,
            outset: grown(visible, outset, drawn.zoom, clip),
        });
        let bounds = Rect {
            x: x * s,
            y: y * s,
            w: w * s,
            h: h * s,
        };
        PaintedBox {
            visible,
            bounds,
            op,
            darken,
            drawn,
            secret: false,
            hidden: false,
        }
    }

    /// The shape in place of a hidden secret: the element's box with its corners, in one colour.
    fn paint_solid(&mut self, radii: [f32; 4], at: &PaintedBox) {
        let s = self.scale * at.drawn.zoom;
        push_visible_quad(
            self.scene,
            Quad {
                bounds: at.bounds,
                radii: radii.map(|r| length(r) * s),
                fill: fade(self.solid, at.op),
                border_width: 0.0,
                border: TRANSPARENT,
            },
        );
    }

    /// Notes where the focus ring goes when element `id` (visual `v`, painted in `clip` as
    /// `at`) is the one that shows it.
    fn note_ring(&mut self, id: ElementId, v: &PlainVisual, clip: Option<Box4>, at: &PaintedBox) {
        if let Some((_, color)) = self.ring.filter(|&(r, _)| r == id) {
            self.ring_at = Some(Ring {
                own: at.drawn.own,
                zoom: at.drawn.zoom,
                radii: v.radii,
                clip,
                color: fade(color, at.op),
                width: ring_dp(v.focus_ring_width, FOCUS_RING_WIDTH_DP),
                offset: ring_dp(v.focus_ring_offset, FOCUS_RING_OFFSET_DP),
                gap: v.focus_ring_gap.map(|gap| fade(gap, at.op)),
            });
        }
    }

    /// Paints the ring that is noted, if one is: after the main walk, or at its very end for an
    /// on-top element's. The scene is at darken 0 for it, whatever its element was drawn
    /// under, since a ring is painted after what a darkened page covers.
    fn push_ring_now(&mut self) {
        let Some(r) = self.ring_at.take() else {
            return;
        };
        self.set_darken(0.0);
        let surface = self.surface;
        push_ring(self.scene, r, (0.0, 0.0, surface.0, surface.1), self.scale);
    }

    /// Tells the scene to darken what is pushed next by `darken`, when that is not already so.
    fn set_darken(&mut self, darken: f32) {
        if self.scene_darken != darken {
            self.scene_darken = darken;
            self.scene.set_darken(darken);
        }
    }

    /// Notes the box of an element that shows a secret, for the glass painted after it (the box of
    /// a secret, what is drawn in one or past it, sensitive text): its
    /// border box grown to hold where its text was laid, which can run past a box too small for
    /// it, cut to its clip. Opacity does not matter: a secret that fades out counts until it is
    /// gone.
    fn note_secret(
        &mut self,
        element: &Element,
        at: &PaintedBox,
        text_at: Option<Box4>,
        clip: Option<Box4>,
    ) {
        let secret = element.secret_box
            || (at.secret && draws(element))
            || element.text.as_ref().is_some_and(TextContent::holds_secret)
            || element.canvas.as_ref().is_some_and(Canvas::shows_secret);
        if !secret {
            return;
        }
        let own = at.drawn.own;
        let all = text_at.map_or(own, |lines| around(own, lines));
        let shown = clip.map_or(all, |c| intersect(all, c));
        if may_show(shown) {
            self.secrets.note(px_rect(shown, self.scale));
        }
    }

    /// The element's shadow and its glass, or its quad (background and border), each when it
    /// shows.
    fn paint_box(&mut self, v: &PlainVisual, glass: Option<&GlassStyle>, at: &PaintedBox) {
        // Px per dp of the element's own lengths.
        let s = self.scale * at.drawn.zoom;
        let (scene, bounds, op) = (&mut *self.scene, at.bounds, at.op);
        if let Some(shadow) = v.shadow {
            let color = fade(shadow.color, op);
            if color.3 > 0 {
                scene.push_shadow(Shadow {
                    bounds: Rect {
                        y: bounds.y + offset(shadow.dy) * s,
                        ..bounds
                    },
                    radius: length(v.radii[0]) * s,
                    blur: length(shadow.blur) * s,
                    color,
                });
            }
        }
        let radii = v.radii.map(|r| length(r) * s);
        if let Some(glass) = glass {
            self.paint_glass(glass, bounds, radii, (s, op));
            return;
        }
        let (border_width, border) = match v.border {
            Some((bw, c)) => (length(bw) * s, fade(c, op)),
            None => (0.0, TRANSPARENT),
        };
        push_visible_quad(
            scene,
            Quad {
                bounds,
                radii,
                fill: v.background.map_or(TRANSPARENT, |c| fade(c, op)),
                border_width,
                border,
            },
        );
    }

    /// The glass of an element over `bounds` with `radii`, its lengths drawn at `px_per_dp` and
    /// faded by `op`: its fallback where it could show a secret painted before it, and one
    /// quad of the fallback and the border in a build without the glass pass.
    fn paint_glass(
        &mut self,
        style: &GlassStyle,
        bounds: Rect,
        radii: [f32; 4],
        (px_per_dp, op): (f32, f32),
    ) {
        let mut glass = style.in_px(bounds, radii, px_per_dp, op);
        // The scene drops a surface with a NaN, and the black shapes under it would be seen whole. Not
        // asked by the reach: a surface just outside its clip shows its shadow inside it.
        if cfg!(feature = "glass") && !glass.is_drawable() {
            return;
        }
        // The shadow and the outline lie under the surface whether the glass or its fallback is
        // drawn; they read nothing under them, so the secret rule does not ask about them. The
        // surface follows at once, so the scene takes both as its own and keeps them out of its
        // backdrop.
        let shadow = style.shadow_in_px(bounds, radii[0], px_per_dp, op);
        let outline = style.outline_in_px(bounds, radii, px_per_dp, op);
        for dark in [shadow, outline].into_iter().flatten() {
            self.scene.push_shadow(dark);
        }
        if !cfg!(feature = "glass") {
            push_visible_quad(
                self.scene,
                Quad {
                    bounds,
                    radii,
                    fill: fade(glass.fallback, op),
                    border_width: glass.border_width,
                    border: fade(glass.border, op),
                },
            );
            return;
        }
        if let Some(reach) = self.scene.glass_reach(&glass) {
            glass.fallback_only = self.secrets.show_through(reach);
            self.scene.push_glass(glass);
        }
    }

    /// The element's text `t` in its content box (its laid-out size in dp, inside
    /// `padding_edges`): an editor's text, caret and marks, or plain text. `scroller` is its
    /// nearest clipping scroller's visible box. The text is laid out at the content box as
    /// laid out, never as drawn, and drawn at its zoom: a scale moves no layout. Returns where
    /// the lines of a secret lie (dp as drawn), or `None` for other text and when it painted none.
    fn paint_text(
        &mut self,
        t: &mut TextContent,
        padding_edges: Edges,
        at: &PaintedBox,
        scroller: Option<Box4>,
    ) -> Option<Box4> {
        let (s, z, (x, y, _, _)) = (self.scale, at.drawn.zoom, at.drawn.own);
        let (w, h) = at.drawn.size;
        let p = clamped_edges(padding_edges);
        let content_w = w - p.start - p.end;
        let content_h = h - p.top - p.bottom;
        let secret = at.secret || t.holds_secret();
        let color = fade(t.color, at.op);
        let origin = ((x + p.start * z) * s, (y + p.top * z) * s);
        if t.edit.is_some() {
            let place = EditPlace {
                origin,
                content_origin: (p.start, p.top),
                scale: s,
                zoom: z,
                window_width: self.surface.0,
                scroller: scroller.map(|c| [c.0, c.1, c.2, c.3]),
                color,
                opacity: at.op,
            };
            if content_h <= 0.0 {
                return None;
            }
            self.paint_editor(t, content_w, &place, secret)
        } else if content_w > 0.0
            && content_h > 0.0
            && color.3 > 0
            && let mut turn = t.turn
            && let laid = t.for_paint(self.text, self.adjust, content_w * s)
            && laid.lines.iter().any(|l| !l.glyphs.is_empty())
        {
            // An empty content box shows no text, like the quad guard above.
            self.text
                .draw_text_layout(self.scene, laid, origin, z, color, &mut turn);
            let lines = secret.then(|| lines_box(laid, origin, z, s));
            t.turn = turn;
            lines
        } else {
            None
        }
    }

    /// An editor's text, caret and marks, its content box `content_w` dp wide (as laid out)
    /// and placed as `place` says. An editor paints its caret and marks even with no glyphs to
    /// show. An empty (or blank) one is measured 0 wide in a row, and gets the caret's width so
    /// it still shows its caret and publishes its geometry. One with text squeezed to no width
    /// paints nothing, like other text, rather than wrap a grapheme a line.
    /// Returns where the lines of a `secret` lie, as [`Painting::paint_text`] does.
    fn paint_editor(
        &mut self,
        t: &mut TextContent,
        content_w: f32,
        place: &EditPlace,
        secret: bool,
    ) -> Option<Box4> {
        let blank = || t.content.chars().all(char::is_whitespace);
        let width = if content_w > 0.0 {
            content_w
        } else if blank() {
            editable::CARET_WIDTH_DP
        } else {
            return None;
        };
        let laid = Rc::clone(t.for_paint(self.text, self.adjust, width * self.scale));
        let edit = t.edit.as_mut().expect("the caller checked it is an editor");
        let lines = secret.then(|| lines_box(&laid, place.origin, place.zoom, self.scale));
        editable::paint(self.scene, self.text, edit, laid, place, &mut t.turn);
        lines
    }

    /// The element's icon in its content box (its laid-out size in dp, inside `padding_edges`),
    /// at its opacity and zoom.
    fn paint_icon(&mut self, icon: &IconContent, padding_edges: Edges, at: &PaintedBox) {
        let rect = self.content_px(padding_edges, at);
        icon::draw(
            self.scene,
            self.text,
            &icon.data,
            rect,
            at.drawn.zoom,
            fade(icon.color, at.op),
        );
    }

    /// The content box (inside `padding_edges`) of an element painted as `at`, in physical px
    /// as drawn: where text, an icon and a picture go.
    fn content_px(&self, padding_edges: Edges, at: &PaintedBox) -> Rect {
        let (z, (x, y, _, _)) = (at.drawn.zoom, at.drawn.own);
        let (w, h) = at.drawn.size;
        let ps = self.scale * z;
        let p = clamped_edges(padding_edges);
        Rect {
            x: (x + p.start * z) * self.scale,
            y: (y + p.top * z) * self.scale,
            w: (w - p.start - p.end).max(0.0) * ps,
            h: (h - p.top - p.bottom).max(0.0) * ps,
        }
    }

    /// Image element `id`'s picture, fitted into its content box (inside the padding of
    /// `radii_padding`) with the element's corner radii, at its opacity: one picture once the
    /// cache has it on the GPU, nothing before. Every paint that gives it a box of some area
    /// draws it in the cache, which marks it drawn and starts its decode; a state the cache
    /// answers that differs from the element's last is noted for the app to publish.
    fn paint_image(
        &mut self,
        id: ElementId,
        image: &mut ImageContent,
        (radii, padding_edges): ([f32; 4], Edges),
        at: &PaintedBox,
    ) {
        let rect = self.content_px(padding_edges, at);
        if !(rect.w > 0.0 && rect.h > 0.0) {
            return;
        }
        // A covering decode is as large as Cover draws the picture, past the box on one axis.
        let cover = image.fit == ImageFit::Cover;
        let found = self.images.draw(
            image.image.handle(),
            ask_for(rect.w, rect.h),
            cover,
            self.warnings,
        );
        let state = ImageState::from(found);
        if state != image.drawn {
            image.drawn = state;
            self.image_changes.push(id);
        }
        let Found::Shown(picture) = found else {
            return;
        };
        let opacity = (at.op * 255.0).round().clamp(0.0, 255.0) as u8;
        if opacity == 0 {
            return;
        }
        let texels = (picture.width_px as f32, picture.height_px as f32);
        let (bounds, uv) = fit_picture(image.fit, rect, texels);
        let s = self.scale * at.drawn.zoom;
        self.scene.push_picture(Picture {
            bounds,
            uv,
            radii: radii.map(|r| length(r) * s),
            opacity,
            texture: picture.slot,
            generation: picture.generation,
            opaque: picture.opaque,
            secret: at.secret,
        });
    }

    /// The element's canvas, its paint callback run clipped to its box. Its painter maps dp
    /// with one factor, so it is given the zoomed scale and the box's origin divided by the
    /// zoom, which puts every point where the box is drawn. True when a solid shape was drawn in place
    /// of the canvas, as its text is a secret and secrets are hidden.
    fn paint_canvas(&mut self, canvas: &mut Canvas, at: &PaintedBox) -> bool {
        let (x, y, _, _) = at.drawn.own;
        let z = at.drawn.zoom;
        // Clipped to its box; an empty or fully faded one would show nothing.
        self.scene.push_clip(at.bounds);
        let place = Place {
            origin: (x / z, y / z),
            size: at.drawn.size,
            scale: self.scale * z,
            opacity: at.op,
            adjust: self.adjust,
            secret: at.secret,
            hide_secrets: self.hide_secrets,
        };
        let images = (&mut *self.images, self.warnings);
        let before = self.scene.mark();
        canvas.paint(self.scene, self.text, images, place);
        // Only the paint tells whether its text is a secret. Then all it pushed is taken back, not
        // painted over: a shape that fades would let it through.
        let hidden = self.hide_secrets && canvas.shows_secret();
        if hidden {
            self.scene.rewind(before);
            self.paint_solid([0.0; 4], at);
        }
        self.scene.pop_clip();
        hidden
    }

    /// Pushes `element`'s children (it is painted as `at`) to paint next, in order, mapped by
    /// its transform, inside its clip when it clips (and as the clipping scroller when it
    /// scrolls), at its opacity and darken. A subtree at scale 0 shows nothing and is not walked.
    fn push_children(
        &mut self,
        element: &Element,
        at: &PaintedBox,
        clip: Option<Box4>,
        scroller: Option<Box4>,
    ) {
        let Some((origin, zoom)) = child_space(at.drawn, &element.transform) else {
            return;
        };
        let v = element.visual;
        let child_clip = if v.clip {
            self.scene.push_clip(at.bounds);
            self.stack.push(Step::PopClip);
            Some(at.visible)
        } else {
            clip
        };
        let child_scroller = if v.clip && element.scrollable {
            Some(at.visible)
        } else {
            scroller
        };
        for &child in element.children.iter().rev() {
            self.stack.push(Step::Paint(Paint {
                id: child,
                origin,
                zoom,
                clip: child_clip,
                scroller: child_scroller,
                opacity: at.op,
                darken: at.darken,
                lifted: false,
                secret: at.secret,
                hidden: at.hidden,
            }));
        }
    }
}

/// Where the children of an element drawn as `drawn` are drawn under its transform `t`: the
/// origin their layout offsets are added to (in dp as drawn) and their zoom.
///
/// A child's point `q` (laid out, from the element's top-left) is drawn at
/// `P + k * (e + z * q - P) + z * (dx, dy)`, where `e` is the element's drawn top-left, `z` its
/// zoom, `k` the transform's scale and `P` its pivot on the drawn box: the translation is in
/// the element's own dp, so it scales with the ancestors' zoom. At a scale of exactly 1 the
/// pivot drops out and the translation is added as it always was. `None` when the children's
/// zoom is not above 0 or not finite.
fn child_space(drawn: Drawn, t: &Transform) -> Option<((f32, f32), f32)> {
    let (x, y, w, h) = drawn.own;
    let z = drawn.zoom;
    let k = t.scale;
    // Nested scales can multiply to 0 (or overflow) in `f32` though each is above 0: such a
    // subtree is not walked, so no zoom of 0 or infinity is ever divided by.
    let zoom = z * k;
    if zoom <= 0.0 || !zoom.is_finite() {
        return None;
    }
    if k == 1.0 {
        return Some(((x + z * t.dx, y + z * t.dy), z));
    }
    let (px, py) = (x + t.pivot.0 * w, y + t.pivot.1 * h);
    Some((
        (px + k * (x - px) + z * t.dx, py + k * (y - py) + z * t.dy),
        zoom,
    ))
}

/// The map from an element's own dp (as laid out) to the local dp of one of its ancestors:
/// `at + k * q` for a point `q`, where `k` is the product of the scales on the way.
#[derive(Clone, Copy)]
pub(crate) struct Lift {
    pub at: (f32, f32),
    pub k: f32,
}

impl Lift {
    /// The map of an element to itself.
    pub const SELF: Lift = Lift {
        at: (0.0, 0.0),
        k: 1.0,
    };

    /// This map, taken one level up: from the local dp of the element's parent, whose laid-out
    /// size is `parent_size` and whose transform is `t`, given that the element's own box is at
    /// `frame` in the parent's content. A point `p` of the parent's content is at
    /// `c + k * (p - c) + (dx, dy)` in the parent's own dp, where `c` is the pivot on the
    /// parent's box: [`child_space`]'s map in the parent's dp, before its zoom. At a scale of
    /// exactly 1 the pivot's term is `0 * c`, which is exactly 0, and the rest is the sum
    /// `dx + (frame + at)`, so a tree with no scale gets the sums it always did.
    pub fn up(self, frame: (f32, f32), parent_size: (f32, f32), t: &Transform) -> Lift {
        let k = t.scale;
        let (cx, cy) = (t.pivot.0 * parent_size.0, t.pivot.1 * parent_size.1);
        Lift {
            at: (
                (1.0 - k) * cx + t.dx + k * (frame.0 + self.at.0),
                (1.0 - k) * cy + t.dy + k * (frame.1 + self.at.1),
            ),
            k: k * self.k,
        }
    }
}

/// The smallest box that holds `a` and `b`.
fn around(a: Box4, b: Box4) -> Box4 {
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    let (right, bottom) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
    (x, y, right - x, bottom - y)
}

/// Pushes `quad` when its fill or its border shows.
fn push_visible_quad(scene: &mut Scene, quad: Quad) {
    if quad.fill.3 > 0 || (quad.border_width > 0.0 && quad.border.3 > 0) {
        scene.push_quad(quad);
    }
}

/// Whether `element` draws something of its own besides its shadow.
fn draws(element: &Element) -> bool {
    element.text.is_some()
        || element.canvas.is_some()
        || element.icon.is_some()
        || element.image.is_some()
        || element.glass.is_some()
        || element.visual.background.is_some()
        || element.visual.border.is_some()
}

/// The box of the lines of `laid`, drawn at `origin` (px) and `zoom`, in dp as drawn at scale
/// `s`, as wide as its farthest caret stop: trailing spaces are not in a layout's width, and a
/// selection or the caret can lie on them. It is grown on every side by half a line or half the
/// font's size, the larger: a glyph's ink may pass its line's box, the more the closer the lines.
fn lines_box(laid: &TextLayout, origin: (f32, f32), zoom: f32, s: f32) -> Box4 {
    let margin = laid.line_px.max(laid.px()) / 2.0;
    let stops = laid.lines.iter().flat_map(|line| &line.carets);
    let width = stops.fold(laid.width, |widest, &(_, x)| widest.max(x));
    let dp = |px: f32| px * zoom / s;
    (
        origin.0 / s - dp(margin),
        origin.1 / s - dp(margin),
        dp(width + 2.0 * margin),
        dp(laid.height + 2.0 * margin),
    )
}

/// Whether a secret's box `b` may show anything: not when a side is 0 or less. A NaN side may,
/// since `PixelEdges::meets` takes a NaN box as meeting everything: the safe side.
pub(crate) fn may_show(b: Box4) -> bool {
    !(b.2 <= 0.0 || b.3 <= 0.0)
}

/// `b` (dp) in physical px at scale `s`.
fn px_rect(b: Box4, s: f32) -> Rect {
    Rect {
        x: b.0 * s,
        y: b.1 * s,
        w: b.2 * s,
        h: b.3 * s,
    }
}

/// Where the focus ring goes, noted during the walk: its element's box (dp as drawn), radii, the
/// clip it was painted in (dp), its colour, faded as the element was, and its width, offset and
/// gap colour, which [`Visual`] sets.
struct Ring {
    own: Box4,
    /// The zoom its element was drawn at: the ring's width, offset and radii scale with it.
    zoom: f32,
    radii: [f32; 4],
    clip: Option<Box4>,
    color: Rgba,
    /// Already held to the bound by [`ring_dp`], in dp before the zoom.
    width: f32,
    offset: f32,
    /// The gap's colour, faded as the ring's is.
    gap: Option<Rgba>,
}

/// A focus ring's width or offset from an element's visual: held to 0..=[`MAX_FOCUS_RING_DP`],
/// and `default` for a negative or non-finite value, which an element can only bind by mistake.
fn ring_dp(value: f32, default: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value.min(MAX_FOCUS_RING_DP)
    } else {
        default
    }
}

/// Whether `inner` lies wholly inside `outer`.
fn contains(outer: Box4, inner: Box4) -> bool {
    inner.0 >= outer.0
        && inner.1 >= outer.1
        && inner.0 + inner.2 <= outer.0 + outer.2
        && inner.1 + inner.3 <= outer.1 + outer.3
}

/// The focus ring `r`, at scale `s`: its width wide and its offset outside the
/// box, its corners rounded as the element's are, further out (square ones stay square). Where
/// that would not fit inside the clip the element had (and the `surface`), which would cut
/// it, it is drawn over the box's own outer edge instead, with the box's radii: a full-width
/// row in a list still shows all four sides. A gap, when the element sets one, is drawn first:
/// the band between the box and the ring, or just inside the ring where it is over the edge.
/// A ring of no width draws neither.
fn push_ring(scene: &mut Scene, r: Ring, surface: Box4, s: f32) {
    let (x, y, w, h) = r.own;
    if r.color.3 == 0 || r.width <= 0.0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let z = r.zoom;
    let area = r.clip.map_or(surface, |c| intersect(c, surface));
    let out = (r.offset + r.width) * z;
    let outset = (x - out, y - out, w + 2.0 * out, h + 2.0 * out);
    let fits = contains(area, outset);
    let (b, grow) = if fits { (outset, out) } else { (r.own, 0.0) };
    scene.push_clip(px_rect(area, s));
    if let Some(gap) = r.gap.filter(|gap| gap.3 != 0) {
        push_ring_gap(scene, &r, gap, fits, s);
    }
    scene.push_quad(Quad {
        bounds: px_rect(b, s),
        radii: ring_radii(r.radii, z, grow, s),
        fill: TRANSPARENT,
        border_width: r.width * z * s,
        border: r.color,
    });
    scene.pop_clip();
}

/// The corner radii of a quad `grow` dp (before the zoom `z`) outside the element's box, at
/// scale `s`: a square corner stays square, and one that shrinks past 0 is square.
fn ring_radii(radii: [f32; 4], z: f32, grow: f32, s: f32) -> [f32; 4] {
    radii.map(|radius| {
        let radius = length(radius);
        if radius > 0.0 {
            ((radius * z + grow).max(0.0)) * s
        } else {
            0.0
        }
    })
}

/// The gap of ring `r`, `offset` wide: the box grown by the offset with a border of that width
/// (the band between the box and the ring), or, when the ring is drawn over the box's own edge
/// (`fits` false), the box less the ring's width with a border of that width, inside the ring.
/// Nothing when the offset is 0 or nothing is left inside the ring.
fn push_ring_gap(scene: &mut Scene, r: &Ring, gap: Rgba, fits: bool, s: f32) {
    let (x, y, w, h) = r.own;
    let z = r.zoom;
    let (bounds, grow) = if fits {
        let d = r.offset * z;
        ((x - d, y - d, w + 2.0 * d, h + 2.0 * d), d)
    } else {
        let d = r.width * z;
        ((x + d, y + d, w - 2.0 * d, h - 2.0 * d), -d)
    };
    if r.offset <= 0.0 || bounds.2 <= 0.0 || bounds.3 <= 0.0 {
        return;
    }
    scene.push_quad(Quad {
        bounds: px_rect(bounds, s),
        radii: ring_radii(r.radii, z, grow, s),
        fill: TRANSPARENT,
        border_width: r.offset * z * s,
        border: gap,
    });
}

/// The clear color: the root's background, or `default`.
pub(crate) fn clear_color(tree: &Tree, default: Rgba) -> Rgba {
    tree.root
        .and_then(|r| tree.elements.get(r))
        .and_then(|e| e.visual.background)
        .unwrap_or(default)
}
