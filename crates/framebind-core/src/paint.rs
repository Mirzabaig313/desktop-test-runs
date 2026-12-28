//! The paint walk: goes through the element tree in order and fills a [`Scene`].
//!
//! Layout is in dp and the scene in physical pixels. Boxes, positions and clips are in dp as drawn,
//! after the [`Transform`](crate::Transform)s of the ancestors. An element's own lengths (a radius,
//! a border, padding) are in dp as laid out and get multiplied by `zoom`, the product of the
//! ancestors' scales.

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

/// Where an element was painted, for hit testing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub id: ElementId,
    /// The border box's top-left in the window, unclipped.
    pub origin: (f32, f32),
    /// Laid-out lengths times this are lengths as drawn.
    pub zoom: f32,
    /// The part of the drawn box inside its clipping ancestors.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The drawn box grown by the hit outset, inside the same clip. `None` without an outset, or
    /// when no part of the box shows.
    pub outset: Option<Box4>,
}

impl Hit {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        in_box((self.x, self.y, self.w, self.h), x, y)
    }

    pub fn reaches(&self, x: f32, y: f32) -> bool {
        self.outset.is_some_and(|b| in_box(b, x, y))
    }

    /// Squared distance in dp from the point to the visible box, 0 inside it.
    pub fn distance_squared(&self, x: f32, y: f32) -> f32 {
        let dx = (self.x - x).max(x - (self.x + self.w)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.h)).max(0.0);
        dx * dx + dy * dy
    }

    pub fn placement(&self) -> Placement {
        Placement {
            origin: self.origin,
            zoom: self.zoom,
        }
    }
}

/// An element's top-left in the window and the zoom it is drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub origin: (f32, f32),
    pub zoom: f32,
}

impl Placement {
    /// Maps a point of the window into the element's own dp.
    pub fn local(&self, at: (f32, f32)) -> (f32, f32) {
        (
            (at.0 - self.origin.0) / self.zoom,
            (at.1 - self.origin.1) / self.zoom,
        )
    }
}

/// `(x, y, w, h)` in dp.
type Box4 = (f32, f32, f32, f32);

/// The right and bottom edges are outside.
fn in_box((bx, by, bw, bh): Box4, x: f32, y: f32) -> bool {
    x >= bx && x < bx + bw && y >= by && y < by + bh
}

/// An empty result has size 0, never a negative one.
fn intersect(a: Box4, b: Box4) -> Box4 {
    let x = a.0.max(b.0);
    let y = a.1.max(b.1);
    let r = (a.0 + a.2).min(b.0 + b.2);
    let bottom = (a.1 + a.3).min(b.1 + b.3);
    (x, y, (r - x).max(0.0), (bottom - y).max(0.0))
}

/// Whether `b` shows nothing inside `clip`. A zero-size box counts as inside when its point is,
/// because its children may still show.
pub(crate) fn outside(b: Box4, clip: Box4) -> bool {
    let w = (b.0 + b.2).min(clip.0 + clip.2) - b.0.max(clip.0);
    let h = (b.1 + b.3).min(clip.1 + clip.3) - b.1.max(clip.1);
    w < 0.0 || h < 0.0 || (w == 0.0 && b.2 > 0.0) || (h == 0.0 && b.3 > 0.0)
}

/// The visible box grown by `outset`, inside `clip`. `None` when nothing of the box shows, so an
/// element that is scrolled away has no tap area at the edge of the view.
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
    // A side that the clip cut stays at the clip.
    let wide = (x - start, y - top, w + start + end, h + top + bottom);
    Some(clip.map_or(wide, |c| intersect(wide, c)))
}

struct Paint {
    id: ElementId,
    /// The parent's content origin, with the parent's transform applied.
    origin: (f32, f32),
    zoom: f32,
    /// `None` is the whole surface.
    clip: Option<Box4>,
    /// The visible box of the nearest clipping scroller. An on-top element is clipped to this
    /// alone.
    scroller: Option<Box4>,
    /// Inherited, as is `darken`.
    opacity: f32,
    darken: f32,
    /// An on-top element whose turn has come.
    lifted: bool,
    /// An ancestor is a secret's box, so whatever this element draws is part of the secret.
    secret: bool,
    /// An ancestor is drawn as a solid shape. This element is laid out and hit, but draws nothing.
    hidden: bool,
}

enum Step {
    Paint(Paint),
    PopClip,
}

/// The working lists of the paint walk, kept between paints so that a steady frame does not
/// allocate.
#[derive(Default)]
pub(crate) struct Walk {
    stack: Vec<Step>,
    /// On-top elements, in the order the walk met them.
    put_off: Vec<Paint>,
    /// Glass painted later must not show these.
    secrets: SecretRects,
    /// Image elements whose picture changed its state.
    image_changes: Vec<ElementId>,
}

impl Walk {
    /// Frees the lists, under memory pressure.
    pub(crate) fn release(&mut self) {
        self.stack = Vec::new();
        self.put_off = Vec::new();
        self.secrets.begin();
        self.image_changes = Vec::new();
    }

    /// The image elements whose state changed in the last paint. The app publishes each state and
    /// empties the list.
    pub(crate) fn image_changes(&mut self) -> &mut Vec<ElementId> {
        &mut self.image_changes
    }

    /// The last painted frame goes to the renderer ([`SecretRects::handed_over`]).
    pub(crate) fn handed_over(&mut self) {
        self.secrets.handed_over();
    }

    /// Whether the last frame showed a secret. [`Walk::release`] does not reset it, because that
    /// frame is still on the screen.
    pub(crate) fn shows_secret(&self) -> bool {
        self.secrets.on_screen()
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.stack.capacity() + self.put_off.capacity()
    }
}

pub(crate) struct Painters<'a> {
    pub text: &'a mut TextPainter,
    pub images: &'a mut ImageCache,
    pub warnings: &'a Warnings,
}

/// Paints the tree into `scene` and fills `hits` with the visible box of each painted element, in
/// paint order. Elements outside the clip are skipped with their subtree.
///
/// [On-top](crate::BuildCx::set_on_top) elements are painted after the tree, in the order met. They
/// are clipped only by their nearest clipping scroller, so a field's handles and menu can leave the
/// field but not the scroll view it is in.
///
/// The [focus ring](crate::Semantics::focus_ring) is painted after the walk its element belongs to:
/// later siblings do not cover it, on-top layers do.
///
/// `clear` is the colour the surface is cleared to. The scene uses it to drop a background that
/// would paint the same colour.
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
        let Step::Paint(p) = step else {
            cx.scene.pop_clip();
            continue;
        };
        let Some(element) = elements.get_mut(p.id) else {
            continue;
        };
        if element.on_top && !p.lifted {
            // It lies above the tree, so no ancestor darkens it.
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

/// An element that covers the window is painted from the window's corner, unclipped.
fn at_window(p: &Paint, frame: LayoutFrame) -> Paint {
    Paint {
        // The walk adds the frame's position back.
        origin: (-frame.x, -frame.y),
        zoom: 1.0,
        clip: None,
        scroller: None,
        darken: 0.0,
        ..*p
    }
}

fn start_walk(
    hits: &mut Vec<Hit>,
    unpainted: &mut FxHashSet<ElementId>,
    stack: &mut Vec<Step>,
    put_off: &mut Vec<Paint>,
    root: Option<ElementId>,
) {
    hits.clear();
    // A new set instead of `clear`, which would keep the capacity of the first build.
    if !unpainted.is_empty() {
        *unpainted = FxHashSet::default();
    }
    // Not empty when a canvas callback panicked in the last walk.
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

/// Whether the element shows nothing inside `clip` and is skipped with its subtree.
fn culled(
    v: &PlainVisual,
    glass: Option<&GlassStyle>,
    own: Box4,
    zoom: f32,
    clip: Option<Box4>,
) -> bool {
    let (x, y, w, h) = own;
    // Shadows reach past the box.
    let reach = v.shadow.map_or(0.0, |sh| {
        shadow_spread(length(sh.blur) * zoom) + offset(sh.dy).abs() * zoom
    });
    let reach = reach.max(glass.map_or(0.0, |g| g.dark_reach_dp() * zoom));
    let drawn = (x - reach, y - reach, w + 2.0 * reach, h + 2.0 * reach);
    clip.is_some_and(|c| outside(drawn, c))
}

/// `own` is the border box as drawn, `size` the laid-out size.
#[derive(Clone, Copy)]
struct Drawn {
    own: Box4,
    size: (f32, f32),
    zoom: f32,
}

struct PaintedBox {
    visible: Box4,
    bounds: Rect,
    op: f32,
    darken: f32,
    drawn: Drawn,
    /// The element or an ancestor is a secret's box.
    secret: bool,
    /// The element or an ancestor is drawn as a solid shape, so the children draw nothing.
    hidden: bool,
}

struct Painting<'a> {
    scene: &'a mut Scene,
    text: &'a mut TextPainter,
    images: &'a mut ImageCache,
    warnings: &'a Warnings,
    image_changes: &'a mut Vec<ElementId>,
    hits: &'a mut Vec<Hit>,
    stack: &'a mut Vec<Step>,
    secrets: &'a mut SecretRects,
    /// The element with the focus ring and the ring's colour.
    ring: Option<(ElementId, Rgba)>,
    /// Noted when that element is painted.
    ring_at: Option<Ring>,
    /// The darken the scene has now.
    scene_darken: f32,
    /// Physical px per dp.
    scale: f32,
    adjust: TextAdjust,
    surface: (f32, f32),
    /// With `solid`, the colour of the shape in place of a secret.
    hide_secrets: bool,
    solid: Rgba,
}

/// The colour drawn in place of a hidden secret: a fifth of the way from the page's colour to
/// black, or to white on a dark page. Always opaque.
fn solid_for(page: Rgba) -> Rgba {
    let Rgba(r, g, b, _) = page;
    let light = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1_275;
    let to = if light { 0 } else { 255 };
    let mixed = |c: u8| ((u16::from(c) * 4 + to) / 5) as u8;
    Rgba(mixed(r), mixed(g), mixed(b), 255)
}

/// Whether `element` is drawn as a solid shape while secrets are hidden. A field that shows bullets
/// masks itself.
fn hides(element: &Element) -> bool {
    element.marked_secret
        || (element.secret_box && !element.masks_itself)
        || element.text.as_ref().is_some_and(TextContent::shows_secret)
}

impl Painting<'_> {
    /// Puts the next on-top element on the stack. False when none is left.
    fn resume_put_off(&mut self, put_off: &[Paint], next: &mut usize) -> bool {
        // The main walk just ended. Its ring goes under the on-top layers.
        if *next == 0 {
            self.push_ring_now();
        }
        let (scene, stack, s) = (&mut *self.scene, &mut *self.stack, self.scale);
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
        if let Some(icon) = &element.icon
            && w > 0.0
            && h > 0.0
        {
            self.paint_icon(icon, element.style.padding, &at);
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
        // With the solid shape in its place, the canvas shows no secret.
        if !hidden_canvas {
            self.note_secret(element, &at, text_at, clip);
        }
        if element.children.is_empty() {
            return;
        }
        self.push_children(element, &at, clip, scroller);
    }

    fn push_hit(
        &mut self,
        id: ElementId,
        drawn: Drawn,
        clip: Option<Box4>,
        outset: Edges,
        (op, darken): (f32, f32),
    ) -> PaintedBox {
        let own = drawn.own;
        let visible = clip.map_or(own, |c| intersect(own, c));
        self.hits.push(Hit {
            id,
            origin: (own.0, own.1),
            zoom: drawn.zoom,
            x: visible.0,
            y: visible.1,
            w: visible.2,
            h: visible.3,
            outset: grown(visible, outset, drawn.zoom, clip),
        });
        PaintedBox {
            visible,
            bounds: px_rect(own, self.scale),
            op,
            darken,
            drawn,
            secret: false,
            hidden: false,
        }
    }

    /// The shape in place of a hidden secret.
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

    /// Paints the noted ring, never darkened.
    fn push_ring_now(&mut self) {
        let Some(r) = self.ring_at.take() else {
            return;
        };
        self.set_darken(0.0);
        let surface = self.surface;
        push_ring(self.scene, r, (0.0, 0.0, surface.0, surface.1), self.scale);
    }

    fn set_darken(&mut self, darken: f32) {
        if self.scene_darken != darken {
            self.scene_darken = darken;
            self.scene.set_darken(darken);
        }
    }

    /// Notes where an element shows a secret, for the glass painted after it. Opacity does not
    /// matter: a secret that fades out counts until it is gone.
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
            || element.canvas.as_deref().is_some_and(Canvas::shows_secret);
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

    /// The shadow, then the glass or the background with its border.
    fn paint_box(&mut self, v: &PlainVisual, glass: Option<&GlassStyle>, at: &PaintedBox) {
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

    /// Draws the fallback instead of the glass where the blur or the lens could show a secret.
    fn paint_glass(
        &mut self,
        style: &GlassStyle,
        bounds: Rect,
        radii: [f32; 4],
        (px_per_dp, op): (f32, f32),
    ) {
        let mut glass = style.in_px(bounds, radii, px_per_dp, op);
        // The scene drops a surface with a NaN, which would leave its dark shapes uncovered.
        if cfg!(feature = "glass") && !glass.is_drawable() {
            return;
        }
        // The surface has to follow at once: the scene then takes the shadow and the outline as its
        // own and keeps them out of the backdrop.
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

    /// Lays the text out at its laid-out size and draws it at the zoom, so a transform never
    /// changes the line breaks. Returns where the lines of a secret lie.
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
            self.text
                .draw_text_layout(self.scene, laid, origin, z, color, &mut turn);
            let lines = secret.then(|| lines_box(laid, origin, z, s));
            t.turn = turn;
            lines
        } else {
            None
        }
    }

    /// An empty editor in a row is measured 0 wide. It gets the caret's width, to show the caret
    /// and publish its geometry. With text squeezed to no width it paints nothing, instead of one
    /// grapheme per line.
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

    /// The box inside the padding, in physical px as drawn.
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

    /// Drawing also tells the cache that the picture is in use and starts its decode. Nothing is
    /// painted until the picture is on the GPU.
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
        // With Cover the picture is larger than the box on one axis, and is decoded at that size.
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

    /// Runs the paint callback, clipped to the box. Returns true when a solid shape was drawn in
    /// its place because its text is a hidden secret.
    fn paint_canvas(&mut self, canvas: &mut Canvas, at: &PaintedBox) -> bool {
        let (x, y, _, _) = at.drawn.own;
        let z = at.drawn.zoom;
        // The painter has a single factor from dp to px, so the origin is divided by the zoom.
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
        // Only the paint tells whether the text is a secret. What it pushed is removed and not
        // painted over, because a shape that fades would let it through.
        let hidden = self.hide_secrets && canvas.shows_secret();
        if hidden {
            self.scene.rewind(before);
            self.paint_solid([0.0; 4], at);
        }
        self.scene.pop_clip();
        hidden
    }

    /// A subtree at scale 0 is not walked.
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

/// Where the children of an element drawn as `drawn` go under its transform `t`: their origin and
/// their zoom. `None` when the zoom is not a positive finite number.
///
/// A child's point `q` is drawn at `P + k * (e + z * q - P) + z * (dx, dy)`, with the element's
/// drawn top-left `e` and zoom `z`, the scale `k` and the pivot `P` on the drawn box.
fn child_space(drawn: Drawn, t: &Transform) -> Option<((f32, f32), f32)> {
    let (x, y, w, h) = drawn.own;
    let z = drawn.zoom;
    let k = t.scale;
    // Nested scales can underflow to 0 or overflow.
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

/// Maps a point `q` in an element's own dp to `at + k * q` in the dp of an ancestor.
#[derive(Clone, Copy)]
pub(crate) struct Lift {
    pub at: (f32, f32),
    pub k: f32,
}

impl Lift {
    pub const SELF: Lift = Lift {
        at: (0.0, 0.0),
        k: 1.0,
    };

    /// The same map one level up, into the dp of the element's parent. `frame` is the element's
    /// position in the parent, `t` the parent's transform.
    ///
    /// A point `p` of the parent's content is at `c + k * (p - c) + (dx, dy)`, with the pivot `c`:
    /// the map of [`child_space`] before the parent's zoom.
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

fn around(a: Box4, b: Box4) -> Box4 {
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    let (right, bottom) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
    (x, y, right - x, bottom - y)
}

fn push_visible_quad(scene: &mut Scene, quad: Quad) {
    if quad.fill.3 > 0 || (quad.border_width > 0.0 && quad.border.3 > 0) {
        scene.push_quad(quad);
    }
}

/// Whether `element` draws anything besides its shadow.
fn draws(element: &Element) -> bool {
    element.text.is_some()
        || element.canvas.is_some()
        || element.icon.is_some()
        || element.image.is_some()
        || element.glass.is_some()
        || element.visual.background.is_some()
        || element.visual.border.is_some()
}

/// The box of the lines of `laid`, up to the farthest caret stop: the layout's width leaves out
/// trailing spaces, but a selection can cover them. It is grown by half a line or half the font
/// size, because glyphs can reach out of their line.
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

/// False when a side is 0 or less. True for a NaN, which is the safe answer for a secret.
pub(crate) fn may_show(b: Box4) -> bool {
    !(b.2 <= 0.0 || b.3 <= 0.0)
}

fn px_rect(b: Box4, s: f32) -> Rect {
    Rect {
        x: b.0 * s,
        y: b.1 * s,
        w: b.2 * s,
        h: b.3 * s,
    }
}

/// The focus ring, noted in the walk and painted after it.
struct Ring {
    own: Box4,
    zoom: f32,
    radii: [f32; 4],
    clip: Option<Box4>,
    color: Rgba,
    /// In dp before the zoom, like `offset`, and limited by [`ring_dp`].
    width: f32,
    offset: f32,
    gap: Option<Rgba>,
}

/// Takes `default` for a negative or non-finite value, and limits the rest to
/// [`MAX_FOCUS_RING_DP`].
fn ring_dp(value: f32, default: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value.min(MAX_FOCUS_RING_DP)
    } else {
        default
    }
}

fn contains(outer: Box4, inner: Box4) -> bool {
    inner.0 >= outer.0
        && inner.1 >= outer.1
        && inner.0 + inner.2 <= outer.0 + outer.2
        && inner.1 + inner.3 <= outer.1 + outer.3
}

/// Paints the ring outside the box. Where the clip would cut it, the ring goes over the box's own
/// edge, so a full-width row in a list still shows all four sides.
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

/// The radii of a shape `grow` dp outside the box. Square corners stay square.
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

/// The gap is the band between the box and the ring, or a band inside a ring drawn over the box's
/// edge.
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

/// The root's background, or `default`.
pub(crate) fn clear_color(tree: &Tree, default: Rgba) -> Rgba {
    tree.root
        .and_then(|r| tree.elements.get(r))
        .and_then(|e| e.visual.background)
        .unwrap_or(default)
}
