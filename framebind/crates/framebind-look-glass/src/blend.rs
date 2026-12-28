//! Converts Apple's see-through colours for the renderer.
//!
//! Apple blends in sRGB, where black at 0.5 on white is the grey 128. The renderer blends in linear
//! light, where it is 188. A see-through colour can match Apple's result on one surface only, and
//! comes close on others.

use framebind_core::Rgba;

/// The colour that the renderer's linear blend draws over the opaque `surface` as Apple draws
/// `apple` there. An opaque colour is returned as it is.
///
/// The alpha is exact for the channel in which `apple` and `surface` differ most. It is raised if
/// another channel would otherwise need a value outside 0 to 1.
pub(crate) fn matched(apple: Rgba, surface: Rgba) -> Rgba {
    if apple.3 == u8::MAX {
        return apple;
    }
    let (top, under) = (channels(apple), channels(surface));
    let opacity = f32::from(apple.3) / 255.0;
    let wanted: [f32; 3] = std::array::from_fn(|i| linear(mixed(top[i], under[i], opacity)));
    let (top, under) = (top.map(linear), under.map(linear));
    let apart = |i: usize| (top[i] - under[i]).abs();
    let widest = (1..3).fold(0, |best, i| if apart(i) > apart(best) { i } else { best });
    if apart(widest) == 0.0 {
        return apple;
    }
    let widest = (wanted[widest] - under[widest]) / (top[widest] - under[widest]);
    // The least alpha at which the channel reaches its result with a value from 0 to 1.
    let least = |i: usize| {
        if wanted[i] < under[i] {
            1.0 - wanted[i] / under[i]
        } else {
            (wanted[i] - under[i]) / (1.0 - under[i]).max(f32::EPSILON)
        }
    };
    let share = (0..3).map(least).fold(widest, f32::max);
    let alpha = (share * 255.0).round().clamp(0.0, 255.0);
    if alpha == 0.0 {
        return apple;
    }
    let share = alpha / 255.0;
    let channel = |i: usize| encoded((wanted[i] - under[i] * (1.0 - share)) / share);
    Rgba(channel(0), channel(1), channel(2), alpha as u8)
}

/// The opaque colour that Apple draws for `apple` over the opaque `surface`.
pub(crate) fn laid_over(apple: Rgba, surface: Rgba) -> Rgba {
    let (top, under) = (channels(apple), channels(surface));
    let opacity = f32::from(apple.3) / 255.0;
    let channel = |i: usize| (mixed(top[i], under[i], opacity) * 255.0).round() as u8;
    Rgba(channel(0), channel(1), channel(2), u8::MAX)
}

fn channels(color: Rgba) -> [f32; 3] {
    [color.0, color.1, color.2].map(|c| f32::from(c) / 255.0)
}

fn mixed(top: f32, under: f32, opacity: f32) -> f32 {
    top * opacity + under * (1.0 - opacity)
}

/// Decodes an sRGB channel, 0 to 1, to linear light.
fn linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// Encodes linear light as an sRGB byte: the inverse of [`linear`], clamped.
fn encoded(light: f32) -> u8 {
    let light = light.clamp(0.0, 1.0);
    let channel = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (channel * 255.0).round() as u8
}
