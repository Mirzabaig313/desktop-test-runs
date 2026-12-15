use super::*;

#[test]
fn a_far_curve_is_flattened_and_still_fills_inside() {
    // x(t) = 2e7·t(1-t), y = 10t: the curve bulges far right of a 16 px canvas, so rows
    // 0..10 are covered and the rest is empty.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(0.0, 0.0);
    b.quad_to(1e7, 5.0, 0.0, 10.0);
    b.close();
    let path = b.finish();
    let mask = path.coverage(16, 16, &mut Scratch::new());
    for y in 0..16 {
        for x in 0..16 {
            let c = mask[y * 16 + x];
            if y < 10 {
                assert!(c >= 250, "{x},{y}: {c}");
            } else {
                assert_eq!(c, 0, "{x},{y}");
            }
        }
    }
}

#[test]
fn outline_commands_are_overwritten_when_let_go_of() {
    use crate::atlas::wiped_by;
    let size = std::mem::size_of::<Command>();
    // Kept whole: overwritten, spare capacity too, when the path goes.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(1.0, 1.0);
    b.line_to(8.0, 1.0);
    b.line_to(8.0, 8.0);
    b.close();
    let path = b.finish();
    let cap = path.commands.capacity();
    assert!(cap >= 4);
    assert_eq!(wiped_by(|| drop(path)), cap * size);
    // Clipped: the unclipped commands go when the clipped ones replace them.
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(0.0, 0.0);
    b.line_to(100.0, 0.0);
    b.line_to(0.0, 10.0);
    b.close();
    let cap = b.path.commands.capacity();
    let mut path = None;
    assert_eq!(wiped_by(|| path = Some(b.finish())), cap * size);
    assert!(!path.expect("finished").commands.is_empty());
}

#[test]
fn a_contour_fully_outside_the_canvas_is_dropped() {
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(50.0, 0.0);
    b.line_to(60.0, 0.0);
    b.line_to(60.0, 10.0);
    b.close();
    assert!(b.finish().commands.is_empty());
    // Inside the canvas and its margin, the path is kept as given (curves too).
    let mut b = PathBuilder::new(Affine::IDENTITY, 16, 16);
    b.move_to(-1.0, 0.0);
    b.quad_to(17.0, 8.0, 0.0, 17.0);
    b.close();
    assert_eq!(b.finish().commands.len(), 3);
}
