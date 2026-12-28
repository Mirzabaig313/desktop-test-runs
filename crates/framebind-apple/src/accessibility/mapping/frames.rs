// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! A node's frame in the view's points. The element classes turn it into the screen's.

use accesskit::Rect;
use accesskit_consumer::NodeRef;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Frame {
    /// `[x, y, width, height]` in the view's points.
    Rect([f64; 4]),
    /// The view's own bounds, for a root with no bounds.
    ViewBounds,
    /// A node with no bounds.
    Zero,
}

pub(crate) fn frame(node: &NodeRef, content_scale: f64) -> Frame {
    match node.bounding_box() {
        Some(bounds) => Frame::Rect(screen_rect(bounds, content_scale)),
        None if node.is_root() => Frame::ViewBounds,
        None => Frame::Zero,
    }
}

/// `[x, y, width, height]` in points. Empty for a bad scale or bounds: UIKit never gets a NaN or an
/// infinity.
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
    // Finite inputs can still overflow.
    if points.iter().all(|n| n.is_finite()) {
        points
    } else {
        [0.0; 4]
    }
}
