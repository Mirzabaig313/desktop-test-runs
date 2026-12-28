//! Icons: path data rasterised once per size into the grey glyph atlas as a coverage mask, then
//! drawn like a glyph ([`TextPainter::draw_icon`](crate::TextPainter::draw_icon)).
//!
//! The painter gives each icon a `u32` id for its atlas key. An icon is identified by its view box,
//! stroke and path data, not by its name, since two crates may each have a "check". Comparing the
//! path text on every draw would be slow, so ids are looked up by the address of the `'static`
//! `paths` slice first. A new address has its content compared once.
//!
//! Path data is compiled in, but it may come from another crate. A malformed path draws nothing, is
//! reported once and never panics.

use zeno::{
    Angle, ArcSize, ArcSweep, Cap, Command, Fill, Join, PathBuilder, Stroke, Style, Vector,
};

use crate::atlas::{Bitmap, wipe};
use crate::hash::FxHashMap;
use crate::raster::blank_bitmap;
use crate::raster::fill::{FillGrid, FirstRow, MAX_FILL_SIDE_PX, Placed};
use crate::raster::work::Work;

/// A vector icon: outlines in a square view box, stroked or filled.
///
/// Icons are compiled in as constants (see `framebind_widgets::icons` for the bundled set).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct IconData {
    /// For tests and debugging. It does not tell icons apart.
    pub name: &'static str,
    /// The side of the square view box the paths are drawn in, from (0, 0). 24 for Lucide.
    pub view_box: f32,
    /// SVG path data (`d` attributes), each path starting with a move.
    pub paths: &'static [&'static str],
    /// `Some(width)`: the paths are stroked `width` view-box units wide, with round caps and joins.
    /// `None`: they are filled (non-zero winding), each over the ones before.
    pub stroke: Option<f32>,
}

impl IconData {
    /// An icon drawn from `paths` in a `view_box` square, stroked `Some(width)` view-box units wide
    /// or filled (`None`).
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

/// Why an icon was not drawn. Returned once per icon by
/// [`TextPainter::draw_icon`](crate::TextPainter::draw_icon).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IconProblem {
    /// Its mask would be larger than a quarter of the atlas's largest side.
    TooBig,
    /// Its path data does not parse, a coordinate lies far outside its view box, or its view box or
    /// stroke width is not a positive, finite size.
    Malformed,
}

impl IconProblem {
    /// The warning kind to report it under.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            IconProblem::TooBig => "IconTooBig",
            IconProblem::Malformed => "IconMalformed",
        }
    }
}

/// Most icons that keep an id. Past it the tables start over. Ids are never reused, so the atlas
/// entries of forgotten ones age out.
const MAX_ICONS: usize = 1024;

/// Most path commands of one icon. Arcs count as the curves they become.
pub(crate) const MAX_ICON_COMMANDS: usize = 4_096;

pub(crate) const MAX_ICON_PATH_BYTES: usize = 64 * 1024;

/// The side of the mask for an icon `side` px wide: rounded, then up to an even number, so an
/// animated size makes at most one atlas entry per 2 px. `None` when that is no pixel, or `side` is
/// not finite.
pub(crate) fn icon_px(side: f32) -> Option<u32> {
    if !side.is_finite() || side <= 0.0 {
        return None;
    }
    // Far past any atlas. Such an icon is refused as too big.
    let n = side.min(65_536.0).round() as u32;
    (n > 0).then_some(n + n % 2)
}

/// Where an icon's `paths` slice lies, with its view box and stroke. The fast way to its id.
#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Address {
    paths: usize,
    len: usize,
    view_box: u32,
    stroke: Option<u32>,
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Content {
    view_box: u32,
    stroke: Option<u32>,
    paths: &'static [&'static str],
}

#[derive(Default)]
pub(crate) struct IconIds {
    by_address: FxHashMap<Address, u32>,
    by_content: FxHashMap<Content, u32>,
    /// So that an icon is reported, and a malformed one parsed, only once.
    problems: FxHashMap<u32, Problems>,
    next: u32,
}

#[derive(Default, Clone, Copy)]
struct Problems {
    too_big: bool,
    malformed: bool,
}

impl IconIds {
    /// `icon`'s id, made on first sight of its content. `None` once every `u32` has been used.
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

    /// Returns `problem` the first time it is reported for icon `id`, then `None`.
    pub(crate) fn report(&mut self, id: u32, problem: IconProblem) -> Option<IconProblem> {
        let p = self.problems.entry(id).or_default();
        let seen = match problem {
            IconProblem::TooBig => std::mem::replace(&mut p.too_big, true),
            IconProblem::Malformed => std::mem::replace(&mut p.malformed, true),
        };
        (!seen).then_some(problem)
    }

    pub(crate) fn is_malformed(&self, id: u32) -> bool {
        self.problems.get(&id).is_some_and(|p| p.malformed)
    }

    /// Starts again from 0. Only while the atlas holds no icon.
    pub(crate) fn clear(&mut self) {
        *self = IconIds::default();
    }
}

/// Cost of a command besides its fill, in units of [`crate::raster::work`].
const COMMAND_WORK: u64 = 200;

/// Bytes of an icon's masks per unit of work.
const MASK_BYTES_A_UNIT: u64 = 8;

/// Rasterises `icon` as a `px` × `px` coverage mask. A mask with no coverage comes back empty (0 ×
/// 0). The cost is counted in `work`, which refuses nothing, because icons come with the app.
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
    // Every path is checked before anything is drawn.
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
        // One stroke for all paths, so overlapping outlines cover once.
        Some(w) => {
            let mut stroke = Stroke::new(w * scale);
            stroke.cap(Cap::Round).join(Join::Round);
            render(&commands, stroke.into(), px, (grid, work), &mut data);
        }
        // Each path is filled on its own and laid over the ones before, as in SVG.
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
        return Ok(blank_bitmap());
    }
    Ok(Bitmap {
        w: px,
        h: px,
        left: 0,
        top: 0,
        data,
    })
}

/// Appends `path`'s commands, in pixels, to `out`. `scratch` is for the view-box ones. Malformed
/// when it does not parse, has more than `room` commands, or has a point more than a mask's side
/// outside the mask, where the fill gets inexact.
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

/// Reads SVG path data into `out`, in view-box units: every command of SVG 1.1, starting with a
/// move. `None` when it is not well formed or has more than `limit` commands.
///
/// A command after a close starts a new subpath at the closed one's start. That move is written
/// out, because zeno needs one.
///
/// zeno's own parser stops quietly at a command cut short ("M4 4 L") and fails on repeated arc
/// groups, which Lucide uses.
fn parse_path(path: &str, limit: usize, out: &mut Vec<Command>) -> Option<()> {
    let mut r = Reader {
        b: path.as_bytes(),
        at: 0,
    };
    let mut current = Vector::ZERO;
    let mut start = Vector::ZERO;
    // The second control point of the last command, when it was a cubic or a quadratic. An `S` or a
    // `T` reflects it.
    let mut cubic: Option<Vector> = None;
    let mut quad: Option<Vector> = None;
    r.space();
    let mut first = true;
    // The last command was a close.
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
            // Checked here too, because a path of nothing but closes is few bytes and many
            // commands.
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

/// `c` reflected about `current`, or `current` itself when the last command left no control point
/// of its kind.
fn reflect(c: Option<Vector>, current: Vector) -> Vector {
    c.map_or(current, |c| current * 2.0 - c)
}

/// Reads one argument group of a `C` or `S`, appends the curve to `out`, and returns its second
/// control point and its end point. For an `S`, `cubic` is the last command's second control point.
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

/// Reads one argument group of an arc, appends the arc to `out` and returns its end point.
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

    /// A sign, digits with a decimal point somewhere among them, an exponent.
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
        // ASCII only, so a valid `str`. A number too large for `f32` becomes infinite and is
        // refused with the point.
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

/// Fills `commands`, or their stroke, into the `px` × `px` mask `into`, which must be all zero.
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
