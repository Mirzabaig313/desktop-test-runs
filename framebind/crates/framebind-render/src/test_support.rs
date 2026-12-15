//! Test helpers shared by the crate's test modules (rule 94: one definition per crate).

use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::scene::{Line, Scene};
use crate::testing::reference::Image;

/// `common.wgsl`, which every shader is prepended with.
pub(crate) const COMMON_WGSL: &str = include_str!("../shaders/common.wgsl");

/// `line.wgsl`, which the line tests read.
pub(crate) const LINE_WGSL: &str = include_str!("../shaders/line.wgsl");

/// `line_clamped.wgsl`, the line shader without the clip test.
pub(crate) const LINE_CLAMPED_WGSL: &str = include_str!("../shaders/line_clamped.wgsl");

/// A colour whose four channels all differ, for tests where the colour does not matter.
pub(crate) const DISTINCT_CHANNELS: Rgba = Rgba(1, 2, 3, 4);

/// A rectangle from its origin and size.
pub(crate) const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// An image of `size` whose pixel `(x, y)` holds the bytes `paint(x, y)`.
pub(crate) fn painted(size: Size, paint: impl Fn(u32, u32) -> [u8; 4]) -> Image {
    let mut image = Image::filled(size, [0; 4]);
    for y in 0..size.h {
        for x in 0..size.w {
            image.pixel_mut(x, y).copy_from_slice(&paint(x, y));
        }
    }
    image
}

/// The same map as the paint walk applies to a scaled subtree, not its arithmetic: a point `q`
/// is drawn at `pivot + k * (q - pivot)`, and every length (a size, a radius, a border or a
/// blur) is multiplied by `k`. At exactly 1 nothing changes, as in the walk.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Zoom {
    pub(crate) k: f32,
    pub(crate) pivot: [f32; 2],
}

impl Zoom {
    /// The scale of 1.
    pub(crate) const NONE: Self = Self {
        k: 1.0,
        pivot: [0.0; 2],
    };

    /// A scale of `k` about `pivot`.
    pub(crate) const fn about(k: f32, pivot: [f32; 2]) -> Self {
        Self { k, pivot }
    }

    /// `point` as drawn.
    pub(crate) fn point(self, point: [f32; 2]) -> [f32; 2] {
        if self.k == 1.0 {
            return point;
        }
        let [px, py] = self.pivot;
        [px + self.k * (point[0] - px), py + self.k * (point[1] - py)]
    }

    /// A length as drawn.
    pub(crate) fn length(self, length: f32) -> f32 {
        if self.k == 1.0 {
            length
        } else {
            length * self.k
        }
    }

    /// `r` as drawn.
    pub(crate) fn rect(self, r: Rect) -> Rect {
        let [x, y] = self.point([r.x, r.y]);
        rect(x, y, self.length(r.w), self.length(r.h))
    }

    /// Four corner radii as drawn.
    pub(crate) fn radii(self, radii: [f32; 4]) -> [f32; 4] {
        radii.map(|radius| self.length(radius))
    }
}

/// A line of `width` from `from` to `to`, in [`DISTINCT_CHANNELS`].
pub(crate) fn line(from: [f32; 2], to: [f32; 2], width: f32) -> Line {
    Line {
        from,
        to,
        width,
        color: DISTINCT_CHANNELS,
    }
}

/// Five lines in one batch under one clip, on a 64 by 64 surface: inside, crossing, inside,
/// inside, crossing.
pub(crate) fn mixed_batch() -> Scene {
    let mut s = Scene::default();
    s.push_clip(rect(10.0, 10.0, 40.0, 40.0));
    s.push_line(line([20.0, 20.0], [30.0, 20.0], 2.0));
    s.push_line(line([0.0, 30.0], [60.0, 30.0], 2.0));
    s.push_line(line([20.0, 40.0], [40.0, 40.0], 2.0));
    s.push_line(line([20.0, 25.0], [40.0, 45.0], 2.0));
    s.push_line(line([30.0, 0.0], [30.0, 60.0], 2.0));
    s
}

/// The text of WGSL function `name` in `source`, from its attribute line (`@vertex`,
/// `@fragment`), if it has one, to its closing brace at the start of a line, with `//`
/// comments removed and whitespace collapsed.
pub(crate) fn wgsl_function(source: &str, name: &str) -> String {
    let fn_start = source
        .find(&format!("\nfn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}"))
        + 1;
    // The line before `fn`, when it is an attribute such as `@vertex`.
    let line_start = source[..fn_start - 1].rfind('\n').map_or(0, |i| i + 1);
    let start = if source[line_start..fn_start].trim_start().starts_with('@') {
        line_start
    } else {
        fn_start
    };
    let len = source[start..]
        .find("\n}")
        .unwrap_or_else(|| panic!("fn {name} is not closed"));
    normalise(&source[start..start + len + 2])
}

/// `text` with `//` comments removed and whitespace collapsed to single spaces.
pub(crate) fn normalise(text: &str) -> String {
    let code: Vec<&str> = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect();
    code.join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
