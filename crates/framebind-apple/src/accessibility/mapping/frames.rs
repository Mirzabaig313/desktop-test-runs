// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! A node's frame in points. The step from the view's points to the screen is UIKit's, in the
//! element classes.

use accesskit::Rect;
use accesskit_consumer::NodeRef;

/// Where a node's frame comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Frame {
    /// `[x, y, width, height]` in the view's points.
    Rect([f64; 4]),
    /// The root has no bounds of its own: its frame is the view's.
    ViewBounds,
    /// A node with no bounds: UIKit gets an empty frame.
    Zero,
}

/// The frame of `node`. Its bounds are in pixels, with the root's scale applied, so the points
/// are the pixels divided by the view's `content_scale`.
pub(crate) fn frame(node: &NodeRef, content_scale: f64) -> Frame {
    match node.bounding_box() {
        Some(bounds) => Frame::Rect(screen_rect(bounds, content_scale)),
        None if node.is_root() => Frame::ViewBounds,
        None => Frame::Zero,
    }
}

/// `bounds_px` as `[x, y, width, height]` in points. A scale that is not a positive number, or
/// bounds that are not numbers, give the empty rectangle: UIKit never gets a NaN or an infinity.
pub(crate) fn screen_rect(bounds_px: Rect, content_scale: f64) -> [f64; 4] {
    if !(content_scale.is_finite() && content_scale > 0.0) {
        return [0.0; 4];
    }
    let points = [
        bounds_px.x0 / content_scale,
        bounds_px.y0 / content_scale,
        bounds_px.width() / content_scale,
        bounds_px.height() / content_scale,
    ];
    // The inputs can be finite while a result is not: a width that overflows, a tiny scale.
    if points.iter().all(|n| n.is_finite()) {
        points
    } else {
        [0.0; 4]
    }
}
