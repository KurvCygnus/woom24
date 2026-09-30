//! F1 M3 wide-mode projection math: the dsda-form FOV extension and the
//! vertical focal. Pure functions over integers/f64 at init time -- never
//! simulation state (iron rule 2). Reference:
//! reference/dsda-doom/prboom2/src/r_main.c:374-409, 698-701.

use std::ffi::c_int;

use crate::doom::tables::FINEANGLES;

// ! Interim dead_code allowance: `mod fov` is crate-private and the viewsize
// ! wiring lands in the next F1 M3 commit; drop this attribute there.
#[allow(dead_code)]
/// The centerx a 4:3-shaped raster of `height` would have (dsda wide_centerx).
pub(super) fn wide_centerx(height: i32) -> i32
{
    ((height as i64 * 320 / 200) / 2).max(1) as i32
}

// ! Interim dead_code allowance: see `wide_centerx`.
#[allow(dead_code)]
/// The Wide-mode effective horizontal FOV in fine-angle units: the base FOV
/// extended by the centerx/wide_centerx ratio (dsda r_main.c:381), clamped to
/// 160 degrees.
pub(super) fn extended_field_of_view(base_fine: c_int, centerx: c_int, wcenterx: c_int) -> c_int
{
    if centerx == wcenterx { return base_fine; }
    let base_rad = base_fine as f64 * std::f64::consts::PI / FINEANGLES as f64;
    let extended = (centerx as f64 * base_rad.tan() / wcenterx as f64).atan()
        * FINEANGLES as f64
        / std::f64::consts::PI;
    let max = (160 * FINEANGLES / 360) as c_int;
    (extended as c_int).clamp(base_fine, max)
}

// ! Interim dead_code allowance: see `wide_centerx`.
#[allow(dead_code)]
/// The fixed-point vertical focal (dsda r_main.c:699 -- i64 intermediates).
pub(super) fn projection_y(height: c_int, centerx: c_int, width: c_int) -> c_int
{
    ((((height as i64 * centerx as i64 * 320) / 200) / width as i64) as c_int) << 16
}

#[cfg(test)]
mod tests
{
    use super::*;

    /// The extension is symmetric around the identity point: a 4:3-shaped raster
    /// (wide_centerx == centerx) keeps the base FOV exactly.
    #[test]
    fn extension_is_identity_at_4_3()
    {
        let base = 2048; // FIELDOFVIEW: 90 degrees in fine-angle units
        assert_eq!(extended_field_of_view(base, 160, 160), base);
    }

    /// Widening extends monotonically and the 160-degree fine-unit clamp holds.
    #[test]
    fn extension_monotonic_and_clamped()
    {
        let base = 2048;
        let a = extended_field_of_view(base, 213, 160); // 16:9-ish at 480p
        assert!(a > base);
        let max = 160 * 8192 / 360; // FINEANGLES = 8192
        assert_eq!(extended_field_of_view(base, 4096, 160), max);
    }

    /// wide_centerx is the 4:3 center for the height: 480p -> (480*320/200)/2.
    #[test]
    fn wide_centerx_matches_4_3_shape()
    {
        assert_eq!(wide_centerx(480), 384); // (480*320/200)/2 = 384
        assert_eq!(wide_centerx(200), 160);
    }

    /// projection_y is the fixed-point vertical focal (dsda r_main.c:699).
    #[test]
    fn projection_y_matches_dsda_form()
    {
        // (480 * 384 * 320 / 200) / 854 << 16 with i64 intermediates:
        let want = ((((480i64 * 384 * 320) / 200) / 854) as i32) << 16;
        assert_eq!(projection_y(480, 384, 854), want);
    }
}
