//! Demo-synchronization surface extracted from `p_maputl`: the six
//! pure geometry computations behind the module's extern entries --
//! approximate distance, the two side-of-line predicates, divline
//! construction, the intercept fraction, and the box-vs-line
//! predicate -- whose exact integer results feed movement, aiming,
//! shooting, and collision decisions every simulation tic.

use std::ffi::c_int;

use crate::doom::c_ffi::{divline_t, line_t};
use crate::doom::m_fixed::{fixed_t, FixedDiv, FixedMul, FRACBITS};

/// Fast approximate Euclidean distance between two points.
///
/// Computes `|dx| + |dy| - min(|dx|, |dy|) / 2`, which over-estimates the
/// true distance by at most ~6 %. Used wherever an exact distance is not
/// required (enemy AI, sound attenuation). Matches `P_AproxDistance` in
/// `p_maputl.c`.
///
/// ## Technical Details
///
/// The wrapping arithmetic is load-bearing: `wrapping_abs` /
/// `wrapping_add` / `wrapping_sub` reproduce the C overflow behavior on
/// extreme fixed-point inputs (no panic, no saturation), and the `>> 1`
/// truncation of the halved smaller magnitude is the pinned vanilla
/// approximation error.
///
/// ## On Calling
///
/// Arguments and result are raw `fixed_t` (16.16) values; never
/// debug-assert on overflow -- truncation on overflow is the pinned
/// behavior demo playback depends on. Pure computation: no state, no
/// threading assumptions.
#[doc(alias = "P_AproxDistance")]
pub fn aprox_distance(dx: fixed_t, dy: fixed_t) -> fixed_t
{
    let dx = dx.wrapping_abs();
    let dy = dy.wrapping_abs();
    if dx < dy
    {
        dx.wrapping_add(dy).wrapping_sub(dx >> 1)
    }
    else
    {
        dx.wrapping_add(dy).wrapping_sub(dy >> 1)
    }
}

/// Return which side of a `line_t` a point lies on.
///
/// Returns 0 if the point is on the front (right-hand) side of the line, or
/// 1 if it is on the back side. Uses the precomputed `line.dx` / `line.dy`
/// and cross-product sign. Matches `P_PointOnLineSide` in `p_maputl.c`.
///
/// ## Technical Details
///
/// The axis-aligned fast paths branch on `line.dx == 0` / `line.dy == 0`
/// BEFORE any multiplication, and the generic arm shifts one factor of
/// each product right by `FRACBITS` (16) to keep the `FixedMul`
/// products inside 32 bits for real map coordinates -- both are pinned
/// (a reassociated cross product flips side decisions on long traces).
/// This predicate consumes the movement scratchpad values that the
/// spechit-overrun emulation can trample (`tmbbox`, catalog G1), so its
/// exact result on trampled inputs is demo-observable.
///
/// ## On Calling
///
/// `line` borrows a live `line_t` whose `v1` must point at a valid
/// `vertex_t`. Raw fixed-point in/out; never debug-assert on overflow.
/// Pure computation, single-thread-safe.
#[doc(alias = "P_PointOnLineSide")]
pub fn point_on_line_side(x: fixed_t, y: fixed_t, line: &line_t) -> c_int
{
    // SAFETY: reads through the borrowed line's `v1` raw pointer; the
    // caller guarantees a valid `vertex_t` (see On Calling).
    unsafe
    {
        if line.dx == 0
        {
            if x <= (*line.v1).x
            {
                return if line.dy > 0 { 1 } else { 0 };
            }
            return if line.dy < 0 { 1 } else { 0 };
        }
        if line.dy == 0
        {
            if y <= (*line.v1).y
            {
                return if line.dx < 0 { 1 } else { 0 };
            }
            return if line.dx > 0 { 1 } else { 0 };
        }
        // ! WAD input reaches these subtractions at i32 extremes
        // ! (extreme-coordinate maps): gcc wraps the signed overflow,
        // ! so the wrap is explicit -- a debug panic would abort a load
        // ! the oracle survives. The sign trick below consumes the
        // ! wrapped values bit-exactly like the C.
        let dx = x.wrapping_sub((*line.v1).x);
        let dy = y.wrapping_sub((*line.v1).y);
        let left = FixedMul(line.dy >> FRACBITS, dx);
        let right = FixedMul(dy, line.dx >> FRACBITS);
        if right < left
        {
            0
        }
        else
        {
            1
        }
    }
}

/// Return which side of a `divline_t` a point lies on.
///
/// Returns 0 (front) or 1 (back). Uses a sign-bit fast path before falling
/// back to a fixed-point cross product. This variant operates on a `divline_t`
/// (ray) rather than a full `line_t`. Matches `P_PointOnDivlineSide` in
/// `p_maputl.c`.
///
/// ## Technical Details
///
/// The sign-bit fast path tests `(dy ^ dx ^ dx_p ^ dy_p) & 0x80000000`
/// and, when the product's sign cannot be trusted to the shifted
/// multiply, decides from `(dy ^ dx_p)` alone -- reproducing the C
/// sign-trick exactly, including the case where it disagrees with the
/// full cross product. The fallback shifts BOTH factors right by 8
/// (not `FRACBITS`) before `FixedMul` -- that pre-shift width is
/// load-bearing for long-trace intercepts.
///
/// ## On Calling
///
/// `line` borrows a live `divline_t`; raw fixed-point in/out; never
/// debug-assert on overflow. Pure computation, single-thread-safe.
#[doc(alias = "P_PointOnDivlineSide")]
pub fn point_on_divline_side(x: fixed_t, y: fixed_t, line: &divline_t) -> c_int
{
    if line.dx == 0
    {
        if x <= line.x
        {
            return if line.dy > 0 { 1 } else { 0 };
        }
        return if line.dy < 0 { 1 } else { 0 };
    }
    if line.dy == 0
    {
        if y <= line.y
        {
            return if line.dx < 0 { 1 } else { 0 };
        }
        return if line.dx > 0 { 1 } else { 0 };
    }
    // ! Same WAD-input wrap posture as [`point_on_line_side`].
    let dx = x.wrapping_sub(line.x);
    let dy = y.wrapping_sub(line.y);
    if ((line.dy ^ line.dx ^ dx ^ dy) & (0x80000000u32 as i32)) != 0
    {
        if ((line.dy ^ dx) & (0x80000000u32 as i32)) != 0
        {
            return 1;
        }
        return 0;
    }
    let left = FixedMul(line.dy >> 8, dx >> 8);
    let right = FixedMul(dy >> 8, line.dx >> 8);
    if right < left
    {
        0
    }
    else
    {
        1
    }
}

/// Populate a `divline_t` from the geometry of a `line_t`.
///
/// Sets `dl.x` / `dl.y` to `line.v1`, and `dl.dx` / `dl.dy` to
/// `line.dx` / `line.dy`. Used to convert a map linedef into a ray for
/// intercept testing. Matches `P_MakeDivline` in `p_maputl.c`.
///
/// ## Technical Details
///
/// Pure field marshalling with no arithmetic: the behavior is the exact
/// field correspondence, which is why the core returns the struct by
/// value and the extern wrapper performs the single pointer store.
///
/// ## On Calling
///
/// `li` borrows a live `line_t` whose `v1` must point at a valid
/// `vertex_t`; the caller must not alias the destination with the
/// source (no in-tree caller does). Single-thread-safe.
#[doc(alias = "P_MakeDivline")]
pub fn make_divline(li: &line_t) -> divline_t
{
    // SAFETY: reads through the borrowed line's `v1` raw pointer; the
    // caller guarantees a valid `vertex_t` (see On Calling).
    unsafe
    {
        divline_t
        {
            x: (*li.v1).x,
            y: (*li.v1).y,
            dx: li.dx,
            dy: li.dy,
        }
    }
}

/// Compute the fractional intercept `t` along `v2` where it crosses `v1`.
///
/// Returns the fixed-point parameter `t` such that `v2.origin + t * v2.dir`
/// is the intersection point. Returns 0 when the lines are parallel
/// (`den == 0`). Below mbf21 this uses the vanilla 8-bit pre-shift to
/// avoid overflow with large fixed-point coordinates; at mbf21 the
/// prboom_4-era 64-bit form replaces it (dsda `p_maputl.c:178-190`).
/// `v2` is the ray being measured; `v1` is the crossing line. Matches
/// `P_InterceptVector` in `p_maputl.c`.
///
/// ## Technical Details
///
/// The `den == 0 -> 0` pin is load-bearing in both arms: a parallel hit
/// reports intercept fraction 0, which the traverser then treats as the
/// nearest hit -- the pinned vanilla value, not a degenerate-case choice.
/// The 8-bit pre-shift of one factor pair keeps the `FixedMul` products
/// inside 32 bits; removing it changes every fraction and desyncs demos,
/// which is why the pre-shift arm is the frozen lower-tier body. The
/// mbf21 arm ([`crate::doom::compat::queries::mbf21_intercept_i64`]) is
/// dsda's i64 form verbatim: the products widen to 64 bits, the
/// denominator shifts back by 16 BEFORE the division, and the final
/// division is C's truncating i64 `/` (Rust `i64 /` matches) with no
/// `FixedDiv` saturation. Same formula family as
/// `p_sight::dtmc::intercept_vector2`.
///
/// ## On Calling
///
/// Both divlines are borrowed reads; the function is pure,
/// allocation-free, and single-thread-safe. `FixedDiv` saturates by
/// sign outside the representable range -- that saturation is pinned
/// upstream behavior, never debug-assert on it.
#[doc(alias = "P_InterceptVector")]
pub fn intercept_vector(v2: &divline_t, v1: &divline_t) -> fixed_t
{
    if crate::doom::compat::queries::mbf21_intercept_i64()
    {
        // mbf21 (T8a audit row 7; developer_spec.md:599-601; dsda
        // p_maputl.c:178-190). Only the PRODUCTS widen; the coordinate
        // differences subtract in 32-bit first, exactly as the C reads.
        // ! The 32-bit coordinate differences wrap by construction (C's
        // ! `fixed_t` subtraction, gcc-release-bit-identical; WAD input
        // ! must not panic). The i64 PRODUCT subtraction is wrapping too,
        // ! but purely defensively: max |i32 product| is
        // ! 2^31 * (2^31 - 1) = 2^62 - 2^31 (the +2^62 corner needs an
        // ! unrepresentable +2^31 factor), so the difference of two
        // ! products is bounded by 2^63 - 2^32 - 2^31 + 1 -- inside i64
        // ! with room to spare -- and the division can never hit the
        // ! i64::MIN / -1 overflow panic from WAD input. Keep both forms
        // ! explicit: nobody should "narrow" the differences back to 32
        // ! bits (that would be the vanilla bug) or unwrap the
        // ! defensive wrapping.
        let mut den = ((v1.dy as i64) * (v2.dx as i64))
            .wrapping_sub((v1.dx as i64) * (v2.dy as i64));
        den >>= 16;
        if den == 0
        {
            return 0;
        }
        let num = ((v1.x.wrapping_sub(v2.x) as i64) * (v1.dy as i64))
            .wrapping_sub((v1.y.wrapping_sub(v2.y) as i64) * (v1.dx as i64));
        (num / den) as fixed_t
    }
    else
    {
        let den = FixedMul(v1.dy >> 8, v2.dx) - FixedMul(v1.dx >> 8, v2.dy);
        if den == 0
        {
            return 0;
        }
        let num = FixedMul((v1.x - v2.x) >> 8, v1.dy) + FixedMul((v2.y - v1.y) >> 8, v1.dx);
        FixedDiv(num, den)
    }
}

/// Determine which side(s) of a linedef an axis-aligned bounding box spans.
///
/// `tmbox` is a 4-element array `[top, bottom, left, right]` in fixed-point
/// map units. Returns 0 if the entire box is on the front side, 1 if entirely
/// on the back side, or -1 if the box straddles the line. Treats the line as
/// infinite. Uses `line.slopetype` to select the fastest test variant
/// (`ST_HORIZONTAL`, `ST_VERTICAL`, `ST_POSITIVE`, or `ST_NEGATIVE`).
///
/// Matches `P_BoxOnLineSide` in `p_maputl.c`.
///
/// ## Technical Details
///
/// The four-arm `slopetype` dispatch is the pinned behavior: the H and V
/// arms compare the box edges against `v1` and flip on the line
/// direction sign, while the diagonal arms reuse `point_on_line_side`
/// on opposite box corners. The `-1` result is what makes
/// `PIT_CheckLine` record a special (the box straddles the line), so
/// any change is demo-observable through collision behavior.
///
/// ## On Calling
///
/// `tmbox` must hold at least the 4 compared slots; `ld` borrows a live
/// `line_t` with a valid `v1`. Raw fixed-point in/out, no overflow
/// guards. Pure computation, single-thread-safe.
#[doc(alias = "P_BoxOnLineSide")]
pub fn box_on_line_side(tmbox: &[c_int], ld: &line_t) -> c_int
{
    // SAFETY: reads through the borrowed line's `v1` raw pointer; the
    // caller guarantees a valid `vertex_t` (see On Calling).
    unsafe
    {
        let mut p1: c_int;
        let mut p2: c_int;
        match ld.slopetype
        {
            0 =>
            {
                // ST_HORIZONTAL
                p1 = (tmbox[0] > (*ld.v1).y) as c_int;
                p2 = (tmbox[1] > (*ld.v1).y) as c_int;
                if ld.dx < 0
                {
                    p1 ^= 1;
                    p2 ^= 1;
                }
            }
            1 =>
            {
                // ST_VERTICAL
                p1 = (tmbox[3] < (*ld.v1).x) as c_int;
                p2 = (tmbox[2] < (*ld.v1).x) as c_int;
                if ld.dy < 0
                {
                    p1 ^= 1;
                    p2 ^= 1;
                }
            }
            2 =>
            {
                // ST_POSITIVE
                p1 = point_on_line_side(tmbox[2], tmbox[0], ld);
                p2 = point_on_line_side(tmbox[3], tmbox[1], ld);
            }
            _ =>
            {
                // ST_NEGATIVE
                p1 = point_on_line_side(tmbox[3], tmbox[0], ld);
                p2 = point_on_line_side(tmbox[2], tmbox[1], ld);
            }
        }
        if p1 == p2
        {
            p1
        }
        else
        {
            -1
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::clear_boom_demo_state;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The mbf21 i64 precision fix (T8a audit row 7; dsda
    /// `p_maputl.c:178-190`, the `>= prboom_4` arm): the identical
    /// geometry yields different fractions under the two formulas.
    ///
    /// Geometry: `v1` crosses the origin with direction
    /// `(2.0, 1.0000153)`, the ray `v2` leaves `(0.5, 0)` heading 45
    /// degrees. The exact fraction is
    /// `num/den = -2147516416 / -4294901760` in raw fixed units --
    /// `0.5000000152`, i.e. fixed `32769.0000152`. The i64 arm
    /// computes `den = -65535` after the `>> 16` and truncates the
    /// division to exactly that: **32769** (the dsda-exact value,
    /// hand-derived through the C expression). The frozen 8-bit
    /// pre-shift arm first trashes `FixedMul(-128, 65537)` to -129
    /// (arithmetic shift floors -128.0000152) and the denominator to
    /// -256, landing on the coarser **33024** -- the ~0.78 % fraction
    /// error the fix exists for.
    #[test]
    fn intercept_vector_i64_flips_only_at_mbf21()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let v1 = divline_t { x: 0, y: 0, dx: 131072, dy: 65537 };
        let v2 = divline_t { x: 32768, y: 0, dx: 65536, dy: 65536 };

        // Frozen half: the 8-bit pre-shift form stands at every landed
        // tier.
        for tier in [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf]
        {
            set_live_complevel(tier);
            clear_boom_demo_state();
            assert_eq!(
                intercept_vector(&v2, &v1),
                33024,
                "{tier:?}: the pre-shift truncation pins the coarser fraction"
            );
        }

        // The flip: at mbf21 the i64 form pins the dsda-exact value.
        set_live_complevel(Complevel::Mbf21);
        clear_boom_demo_state();
        assert_eq!(intercept_vector(&v2, &v1), 32769, "mbf21: the i64 truncation is exact");

        // The `den == 0 -> 0` pin holds in BOTH arms (parallel lines).
        let p1 = divline_t { x: 0, y: 0, dx: 65536, dy: 65536 };
        let p2 = divline_t { x: 0, y: 65536, dx: 65536, dy: 65536 };
        assert_eq!(intercept_vector(&p2, &p1), 0, "mbf21: parallel reports 0");

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert_eq!(intercept_vector(&p2, &p1), 0, "frozen: parallel reports 0");
    }
}
