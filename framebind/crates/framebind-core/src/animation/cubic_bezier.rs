//! The curve behind [`Easing::Standard`](super::Easing::Standard): CSS `cubic-bezier`.

/// CSS `cubic-bezier(x1, y1, x2, y2)` at `x` in 0..=1 (`x1` and `x2` in 0..=1, so x(t) is
/// monotonic): solve x(t) = x by Newton's method from t = x, falling back to bisection when
/// the slope is too flat or Newton has not converged, then return y(t).
pub(super) fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    // B(t) = 3(1−t)²t·p1 + 3(1−t)t²·p2 + t³, as a polynomial.
    let coefficients = |p1: f64, p2: f64| {
        let c = 3.0 * p1;
        let b = 3.0 * (p2 - p1) - c;
        let a = 1.0 - c - b;
        (a, b, c)
    };
    let (ax, bx, cx) = coefficients(x1, x2);
    let (ay, by, cy) = coefficients(y1, y2);
    let curve_x = |t: f64| ((ax * t + bx) * t + cx) * t;
    let slope_x = |t: f64| (3.0 * ax * t + 2.0 * bx) * t + cx;
    const EPSILON: f64 = 1e-7;

    let mut t = x;
    let mut solved = false;
    for _ in 0..8 {
        let error = curve_x(t) - x;
        if error.abs() < EPSILON {
            solved = true;
            break;
        }
        let slope = slope_x(t);
        if slope.abs() < 1e-6 {
            break;
        }
        t -= error / slope;
        if !(0.0..=1.0).contains(&t) {
            break;
        }
    }
    if !solved {
        let (mut lo, mut hi) = (0.0, 1.0);
        t = x;
        for _ in 0..60 {
            let error = curve_x(t) - x;
            if error.abs() < EPSILON {
                break;
            }
            if error < 0.0 {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) / 2.0;
        }
    }
    ((ay * t + by) * t + cy) * t
}
