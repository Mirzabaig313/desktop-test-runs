//! Apple's see-through colours, as the renderer has to be given them.
//!
//! Apple blends in sRGB: its black at 0.5 on white is the grey 128. The renderer blends in linear
//! light, where the same colour gives 188, so every see-through colour of Apple's would be drawn
//! too weak. [`matched`] changes the colour so that the linear blend gives Apple's result on the
//! surface the colour is used on most. No see-through colour can give it on every surface; on the
//! others it is close (the tests hold how close).

use framebind_core::Rgba;

/// `apple`, a colour of Apple's, as the colour the renderer draws to the same result over the
/// opaque `surface`. An opaque colour is itself.
///
/// The new alpha is the one the linear blend needs in the channel where `apple` and `surface` are
/// furthest apart, which keeps Apple's value there. The other channels take what that alpha leaves
/// to reach their own result. A channel that would need a value under 0 or over 1 for that raises the
/// alpha to the least one that does not, so every channel is exact to the rounding of a byte.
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
    // The least share at which the channel reaches its result with a value from 0 to 1.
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

/// `apple` laid over the opaque `surface` as Apple draws it, as one opaque colour: for a colour
/// that is used on that surface alone.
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

/// An sRGB channel, 0 to 1, in linear light.
fn linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// The byte of the sRGB channel of `light`: the inverse of [`linear`], held to 0 to 1.
fn encoded(light: f32) -> u8 {
    let light = light.clamp(0.0, 1.0);
    let channel = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (channel * 255.0).round() as u8
}
