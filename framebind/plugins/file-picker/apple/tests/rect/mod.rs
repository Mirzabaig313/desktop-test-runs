//! `CGRect`, for the windows of the two programs a person runs.

use objc2::encode::{Encode, Encoding};

/// `CoreGraphics/CGGeometry.h`: the origin, then the size.
#[repr(C)]
pub struct Rect(pub [f64; 2], pub [f64; 2]);

// SAFETY: the encoding of `CGRect`, whose four fields are `double`s in this order.
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[
            Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
            Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
        ],
    );
}
