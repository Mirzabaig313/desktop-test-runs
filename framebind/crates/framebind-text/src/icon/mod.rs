//! Icons: vector outlines rasterised once per size into the grey glyph atlas as an 8-bit
//! coverage mask, then drawn as a glyph is, tinted with a colour
//! ([`TextPainter::draw_icon`](crate::TextPainter::draw_icon)). They share the atlas's packing,
//! least-recently-used eviction, wiping and uploads, and the glyph instance kind: an icon is a
//! glyph the painter drew from path data instead of a font.
//!
//! # Identity
//!
//! An atlas key is two small words ([`IconKey`](crate::atlas::IconKey)), so the painter gives
//! each icon a `u32` id. What identifies an icon is its content: the view box, the stroke width
//! and the path data, compared in full. Its `name` does not: two crates may each define a
//! "check" with different outlines, and they must not share pixels.
//!
//! Comparing the content on every draw would hash the path text each frame, so ids are reached
//! through the address of the icon's `paths` slice first. That slice is `'static` and never
//! changes, so within a process an address only ever holds one content (no two different icons
//! share one); an address seen before gives its id with one hash of four words. A new address
//! (the first draw of an icon, or another copy of the same constant, which the compiler may
//! make per crate) has its content compared once, and a copy of known content shares its id
//! and its atlas entries. Addresses differ between builds, but the ids live in one painter in
//! one process, so that does not matter.
//!
//! Path data is compiled in, so it is trusted, but it may come from an outside crate: a
//! malformed path (a parse error, a coordinate far outside the view box, a bad view box or
//! stroke width) draws nothing and is reported once, and nothing in here panics on it.

use zeno::{
    Angle, ArcSize, ArcSweep, Cap, Command, Fill, Join, PathBuilder, Stroke, Style, Vector,
};

use crate::atlas::{Bitmap, wipe};
use crate::hash::FxHashMap;
use crate::raster::fill::{FillGrid, FirstRow, MAX_FILL_SIDE_PX, Placed};
use crate::raster::work::Work;

/// A vector icon: outlines in a square view box, stroked or filled.
///
/// The icons a build uses are compiled in as constants (see `framebind_widgets::icons` for the
/// bundled set); one that is never used is not in the binary. More fields may come, so outside
/// this crate it is built with [`IconData::new`], a `const fn` (fine for a `const`); the fields
/// stay readable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct IconData {
    /// For tests and debugging: never shown, and not what tells icons apart. Two icons are
    /// the same when their view box, stroke and path data are (two crates' "check" with
    /// different outlines are two icons).
    pub name: &'static str,
    /// The side of the square view box the paths are drawn in, from (0, 0): 24 for Lucide.
    pub view_box: f32,
    /// SVG path data (`d` attributes), each path starting with a move.
    pub paths: &'static [&'static str],
    /// `Some(width)`: the paths are stroked `width` view-box units wide, with round caps and
    /// joins. `None`: they are filled (non-zero winding), each over the ones before.
    pub stroke: Option<f32>,
}

impl IconData {
    /// An icon called `name` (for tests and debugging), drawn from `paths` in a `view_box`
    /// square, stroked `Some(width)` view-box units wide or filled (`None`).
    pub const fn new(
        name: &'static str,
        view_box: f32,
        paths: &'static [&'static str],
        stroke: Option<f32>,
    ) -> Self {
        IconData {
            name,
            view_box,
            paths,
            stroke,
        }
    }
}

/// Why an icon was not drawn. The painter returns each problem once per icon, whatever the
/// size, until its glyphs are cleared (see
/// [`TextPainter::draw_icon`](crate::TextPainter::draw_icon)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IconProblem {
    /// Its mask would be larger than a quarter of the atlas's largest side.
    TooBig,
    /// Its path data does not parse, a coordinate lies far outside its view box, or its view
    /// box or stroke width is not a positive, finite size.
    Malformed,
}

impl IconProblem {
    /// The warning kind to report it under: a fixed name, never the icon's data.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            IconProblem::TooBig => "IconTooBig",
            IconProblem::Malformed => "IconMalformed",
        }
    }
}

/// At most this many icons (and as many addresses of them) keep an id; past it the tables
/// start over. Ids are never handed out twice, so the atlas entries of forgotten ids are never
/// hit again and age out. Compiled-in icons number far fewer.
const MAX_ICONS: usize = 1024;

/// The most path commands one icon may hold (arcs count as the curves they become), across its
/// paths; past it the icon is malformed.
pub(crate) const MAX_ICON_COMMANDS: usize = 4_096;

/// The most bytes of path data one icon may hold, across its paths; past it the icon is
/// malformed, before any of it is read.
pub(crate) const MAX_ICON_PATH_BYTES: usize = 64 * 1024;

/// The side, in whole pixels, of the mask an icon `side` px wide is drawn with: rounded, then up
/// to the next even number, so an animated size makes at most one atlas entry per 2 px. `None`
/// when that is no pixel at all (or `side` is not a finite size).
pub(crate) fn icon_px(side: f32) -> Option<u32> {
    if !side.is_finite() || side <= 0.0 {
        return None;
    }
    // Far past any atlas; such an icon is refused as too big.
    let n = side.min(65_536.0).round() as u32;
    (n > 0).then_some(n + n % 2)
}

/// Where an icon's `paths` slice lies, with its view box and stroke: the fast way to its id.
#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Address {
    paths: usize,
    len: usize,
    view_box: u32,
    stroke: Option<u32>,
}

/// What an icon draws: the identity of an id.
#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Content {
    view_box: u32,
    stroke: Option<u32>,
    paths: &'static [&'static str],
}

/// The painter's ids for icons (see the [module](self) docs). Hashed with the framework's
/// [`FxHashMap`]: the keys are compiled-in data, at most [`MAX_ICONS`] of them.
#[derive(Default)]
pub(crate) struct IconIds {
    by_address: FxHashMap<Address, u32>,
    by_content: FxHashMap<Content, u32>,
    /// The problems reported for each id, so an icon is reported (and a malformed one parsed)
    /// once, whatever sizes it is drawn at.
    problems: FxHashMap<u32, Problems>,
    next: u32,
}

/// What [`IconIds::report`] has said of one icon.
#[derive(Default, Clone, Copy)]
struct Problems {
    too_big: bool,
    malformed: bool,
}

impl IconIds {
    /// `icon`'s id, made on first sight of its content. `None` once every `u32` has been
    /// handed out (four billion distinct icons).
    pub(crate) fn id(&mut self, icon: &IconData) -> Option<u32> {
        let view_box = icon.view_box.to_bits();
        let stroke = icon.stroke.map(f32::to_bits);
        let address = Address {
            paths: icon.paths.as_ptr().addr(),
            len: icon.paths.len(),
            view_box,
            stroke,
        };
        if let Some(&id) = self.by_address.get(&address) {
            return Some(id);
        }
        let content = Content {
            view_box,
            stroke,
            paths: icon.paths,
        };
        let id = match self.by_content.get(&content) {
            Some(&id) => id,
            None => {
                let id = self.next;
                self.next = self.next.checked_add(1)?;
                if self.by_content.len() >= MAX_ICONS {
                    self.by_content.clear();
                    self.by_address.clear();
                    self.problems.clear();
                }
                self.by_content.insert(content, id);
                id
            }
        };
        if self.by_address.len() >= MAX_ICONS {
            self.by_address.clear();
        }
        self.by_address.insert(address, id);
        Some(id)
    }

    /// `problem` for icon `id`, the first time it is reported for that icon; `None` after.
    pub(crate) fn report(&mut self, id: u32, problem: IconProblem) -> Option<IconProblem> {
        let p = self.problems.entry(id).or_default();
        let seen = match problem {
            IconProblem::TooBig => std::mem::replace(&mut p.too_big, true),
            IconProblem::Malformed => std::mem::replace(&mut p.malformed, true),
        };
        (!seen).then_some(problem)
    }

    /// Whether icon `id` was found malformed: at no size can it be drawn.
    pub(crate) fn is_malformed(&self, id: u32) -> bool {
        self.problems.get(&id).is_some_and(|p| p.malformed)
    }

    /// Forgets every id and starts again from 0: only while the atlas holds no icon.
    pub(crate) fn clear(&mut self) {
        *self = IconIds::default();
    }
}

/// What a command costs besides its fill, in the units of [`crate::raster::work`]: read from the
/// path data, and turned into the outline of its stroke.
const COMMAND_WORK: u64 = 200;

/// The bytes of its masks that cost one unit: made, laid over each other and looked through.
const MASK_BYTES_A_UNIT: u64 = 8;

/// `icon` as a `px` × `px` coverage mask, or why it cannot be drawn. A mask with no coverage
/// comes back empty (0 × 0), for the atlas to remember as blank. Its paths are filled in `grid`,
/// and what they cost is counted in `work`, which refuses nothing: an icon comes with the app.
pub(crate) fn rasterise(
    icon: &IconData,
    px: u32,
    grid: &mut FillGrid,
    work: &Work,
) -> Result<Bitmap, IconProblem> {
    let view_box = icon.view_box;
    if !(view_box.is_finite() && view_box > 0.0) {
        return Err(IconProblem::Malformed);
    }
    let width = match icon.stroke {
        None => None,
        Some(w) if w.is_finite() && w > 0.0 && w <= view_box => Some(w),
        Some(_) => return Err(IconProblem::Malformed),
    };
    let bytes: usize = icon.paths.iter().map(|p| p.len()).sum();
    if bytes > MAX_ICON_PATH_BYTES {
        return Err(IconProblem::Malformed);
    }
    if px > MAX_FILL_SIDE_PX {
        return Err(IconProblem::TooBig);
    }
    let scale = px as f32 / view_box;
    // Every path is read (and checked) before anything is drawn.
    let (mut commands, mut scratch) = (Vec::new(), Vec::new());
    let mut ends = Vec::with_capacity(icon.paths.len());
    for path in icon.paths {
        // Saturating: a path may end a few commands past its room before it is refused.
        let room = MAX_ICON_COMMANDS.saturating_sub(commands.len());
        outline(path, scale, px, room, &mut scratch, &mut commands)?;
        ends.push(commands.len());
    }
    let len = px as usize * px as usize;
    let masks = 1 + icon.paths.len() as u64;
    work.spend(commands.len() as u64 * COMMAND_WORK + masks * len as u64 / MASK_BYTES_A_UNIT);
    let mut data = vec![0u8; len];
    match width {
        // One stroke of every path: where outlines overlap they cover once, not twice.
        Some(w) => {
            let mut stroke = Stroke::new(w * scale);
            stroke.cap(Cap::Round).join(Join::Round);
            render(&commands, stroke.into(), px, (grid, work), &mut data);
        }
        // Each path filled on its own and laid over the ones before, as SVG paints them.
        None => {
            let mut layer = vec![0u8; len];
            let mut start = 0;
            for &end in &ends {
                layer.fill(0);
                let path = &commands[start..end];
                render(path, Fill::NonZero.into(), px, (grid, work), &mut layer);
                for (d, &l) in data.iter_mut().zip(&layer) {
                    *d = over(*d, l);
                }
                start = end;
            }
            wipe(&mut layer);
        }
    }
    grid.free_large();
    if data.iter().all(|&c| c == 0) {
        return Ok(Bitmap {
            w: 0,
            h: 0,
            left: 0,
            top: 0,
            data: Vec::new(),
        });
    }
    Ok(Bitmap {
        w: px,
        h: px,
        left: 0,
        top: 0,
        data,
    })
}

/// Appends `path`'s commands, in pixels (`scale` px per view-box unit), to `out`, using
/// `scratch` for the view-box ones; more than `room` commands is malformed. Malformed when it
/// does not parse (see [`parse_path`]) or has a point that is not finite or lies more than a
/// mask's side outside the `px` × `px` mask: the fill takes points in fixed point and
/// steps long edges inexactly, so they stay near the mask.
fn outline(
    path: &str,
    scale: f32,
    px: u32,
    room: usize,
    scratch: &mut Vec<Command>,
    out: &mut Vec<Command>,
) -> Result<(), IconProblem> {
    scratch.clear();
    parse_path(path, room, scratch).ok_or(IconProblem::Malformed)?;
    let side = px as f32;
    let near = |p: Vector| -> Result<Vector, IconProblem> {
        let p = p * scale;
        let ok = |v: f32| v.is_finite() && (-side..=2.0 * side).contains(&v);
        if ok(p.x) && ok(p.y) {
            Ok(p)
        } else {
            Err(IconProblem::Malformed)
        }
    };
    for &command in scratch.iter() {
        out.push(match command {
            Command::MoveTo(p) => Command::MoveTo(near(p)?),
            Command::LineTo(p) => Command::LineTo(near(p)?),
            Command::QuadTo(c, p) => Command::QuadTo(near(c)?, near(p)?),
            Command::CurveTo(c1, c2, p) => Command::CurveTo(near(c1)?, near(c2)?, near(p)?),
            Command::Close => Command::Close,
        });
    }
    Ok(())
}

/// Reads SVG path data into `out`, in view-box units: every command of SVG 1.1 (absolute and
/// relative, with implicitly repeated argument groups, an arc's flags written `0` or `1` and
/// numbers with or without exponents), the first one a move. `None` when it is not well formed:
/// an unknown command, a command without whole groups of arguments, anything left over, or
/// more than `limit` commands.
///
/// A command after a close starts a new subpath at the closed one's start, as SVG says; the
/// move is written out, so zeno never gets a line without a move before it (and finding the
/// current point never walks back over a close).
///
/// zeno has a parser for path data, but it stops quietly at a command cut short ("M4 4 L"),
/// and fails on repeated arc groups, which Lucide uses; so the commands are read here and
/// zeno builds the curves (arcs as cubics).
fn parse_path(path: &str, limit: usize, out: &mut Vec<Command>) -> Option<()> {
    let mut r = Reader {
        b: path.as_bytes(),
        at: 0,
    };
    let mut current = Vector::ZERO;
    let mut start = Vector::ZERO;
    // The second control point of the last command, when it was a cubic (`cubic`) or a
    // quadratic (`quad`): an `S` or a `T` reflects it.
    let mut cubic: Option<Vector> = None;
    let mut quad: Option<Vector> = None;
    r.space();
    let mut first = true;
    // The last command was a close: the next one that is not a move starts at `start`.
    let mut closed = false;
    while let Some(&command) = r.b.get(r.at) {
        r.at += 1;
        if first && !matches!(command, b'M' | b'm') {
            return None;
        }
        first = false;
        let upper = command.to_ascii_uppercase();
        if upper == b'Z' {
            out.close();
            // A close is a command like any other: a path of nothing but closes is few bytes
            // and many commands.
            if out.len() > limit {
                return None;
            }
            current = start;
            (cubic, quad) = (None, None);
            closed = true;
            r.space();
            continue;
        }
        if std::mem::take(&mut closed) && upper != b'M' {
            out.move_to(start);
        }
        let relative = command.is_ascii_lowercase();
        let mut groups = 0;
        loop {
            if groups > 0 {
                r.separator();
            }
            if !r.starts_number() {
                break;
            }
            let base = if relative { current } else { Vector::ZERO };
            let (mut next_cubic, mut next_quad) = (None, None);
            match upper {
                b'M' | b'L' => {
                    let p = r.point()? + base;
                    // A move's later pairs are lines.
                    if upper == b'M' && groups == 0 {
                        out.move_to(p);
                        start = p;
                    } else {
                        out.line_to(p);
                    }
                    current = p;
                }
                b'H' => {
                    current = Vector::new(r.number()? + base.x, current.y);
                    out.line_to(current);
                }
                b'V' => {
                    current = Vector::new(current.x, r.number()? + base.y);
                    out.line_to(current);
                }
                b'C' | b'S' => {
                    let (c2, p) = read_cubic(&mut r, upper, cubic, current, base, out)?;
                    next_cubic = Some(c2);
                    current = p;
                }
                b'Q' | b'T' => {
                    let c = if upper == b'Q' {
                        let c = r.point()? + base;
                        r.separator();
                        c
                    } else {
                        reflect(quad, current)
                    };
                    let p = r.point()? + base;
                    out.quad_to(c, p);
                    next_quad = Some(c);
                    current = p;
                }
                b'A' => current = read_arc(&mut r, base, out)?,
                _ => return None,
            }
            (cubic, quad) = (next_cubic, next_quad);
            groups += 1;
            if out.len() > limit {
                return None;
            }
        }
        if groups == 0 {
            return None;
        }
        r.space();
    }
    Some(())
}

/// The control point `c` reflected about `current`, the first control point of an `S` or a
/// `T`; `current` itself when the last command left no control point of its kind.
fn reflect(c: Option<Vector>, current: Vector) -> Vector {
    c.map_or(current, |c| current * 2.0 - c)
}

/// Reads one argument group of a cubic command (`upper` is `C` or `S`), its points offset by
/// `base`, and appends the curve to `out`; returns its second control point and its end point.
/// An `S` takes as its first control point the reflection of `cubic` (the last command's second
/// control point, when it was a cubic) about `current`. `None` when the group does not parse.
fn read_cubic(
    r: &mut Reader<'_>,
    upper: u8,
    cubic: Option<Vector>,
    current: Vector,
    base: Vector,
    out: &mut Vec<Command>,
) -> Option<(Vector, Vector)> {
    let c1 = if upper == b'C' {
        let c1 = r.point()? + base;
        r.separator();
        c1
    } else {
        reflect(cubic, current)
    };
    let c2 = r.point()? + base;
    r.separator();
    let p = r.point()? + base;
    out.curve_to(c1, c2, p);
    Some((c2, p))
}

/// Reads one argument group of an arc command, its end point offset by `base`, and appends
/// the arc to `out`; returns the end point. `None` when the group does not parse.
fn read_arc(r: &mut Reader<'_>, base: Vector, out: &mut Vec<Command>) -> Option<Vector> {
    let rx = r.number()?;
    r.separator();
    let ry = r.number()?;
    r.separator();
    let angle = r.number()?;
    r.separator();
    let large = r.flag()?;
    r.separator();
    let sweep = r.flag()?;
    r.separator();
    let p = r.point()? + base;
    if rx == 0.0 || ry == 0.0 {
        // A radius of zero is a straight line (SVG 1.1, F.6.2).
        out.line_to(p);
    } else {
        let size = if large {
            ArcSize::Large
        } else {
            ArcSize::Small
        };
        let sweep = if sweep {
            ArcSweep::Positive
        } else {
            ArcSweep::Negative
        };
        out.arc_to(rx, ry, Angle::from_degrees(angle), size, sweep, p);
    }
    Some(p)
}

/// A cursor over path data.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self
            .b
            .get(self.at)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0C))
        {
            self.at += 1;
        }
    }

    /// White space with at most one comma in it.
    fn separator(&mut self) {
        self.space();
        if self.b.get(self.at) == Some(&b',') {
            self.at += 1;
            self.space();
        }
    }

    fn starts_number(&self) -> bool {
        self.b
            .get(self.at)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.'))
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.b.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        self.at - from
    }

    /// A number: a sign, digits with a decimal point somewhere among them, an exponent.
    fn number(&mut self) -> Option<f32> {
        let from = self.at;
        if matches!(self.b.get(self.at), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let mut digits = self.digits();
        if self.b.get(self.at) == Some(&b'.') {
            self.at += 1;
            digits += self.digits();
        }
        if digits == 0 {
            return None;
        }
        if matches!(self.b.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.b.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return None;
            }
        }
        // ASCII only, so a valid `str`; a number too large for `f32` is infinite, and refused
        // with the point.
        std::str::from_utf8(&self.b[from..self.at])
            .ok()?
            .parse()
            .ok()
    }

    fn point(&mut self) -> Option<Vector> {
        let x = self.number()?;
        self.separator();
        Some(Vector::new(x, self.number()?))
    }

    fn flag(&mut self) -> Option<bool> {
        let flag = match self.b.get(self.at)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.at += 1;
        Some(flag)
    }
}

/// Fills `commands` (pixels), or their stroke, as `style` says, into the `px` × `px` mask
/// `into`, which is all zero, and counts the work.
fn render(
    commands: &[Command],
    style: Style<'_>,
    px: u32,
    (grid, work): (&mut FillGrid, &Work),
    into: &mut [u8],
) {
    if commands.is_empty() {
        return;
    }
    let placed = Placed {
        width: px,
        height: px,
        shift: Vector::ZERO,
        first_row: FirstRow::Lowest,
        is_dense: true,
    };
    grid.fill_within(work, placed, (0, 0), into, |edges| {
        zeno::apply(commands, style, None, edges);
    });
}

/// Coverage `top` laid over `under`: `under + top × (1 − under)`, rounded.
fn over(under: u8, top: u8) -> u8 {
    let (u, t) = (u16::from(under), u16::from(top));
    (u + (t * (255 - u) + 127) / 255) as u8
}

#[cfg(test)]
mod tests;
