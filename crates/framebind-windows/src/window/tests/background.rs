//! The window's background colour as GDI takes it.

use framebind_render::color::Rgba;

use super::super::colorref;

#[test]
fn a_colour_is_red_green_blue_from_the_low_byte() {
    assert_eq!(colorref(Rgba(0x12, 0x34, 0x56, 0xFF)), 0x0056_3412);
    assert_eq!(colorref(Rgba(255, 255, 255, 0)), 0x00FF_FFFF, "no alpha");
}
