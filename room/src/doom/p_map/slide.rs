//! Slide movement: the slide-state statics, the velocity projection onto
//! the hit wall (`hit_slide_line`), the wall-finding traversal callback,
//! and the three-trace `slide_move` resolver -- bit-exact with the slide
//! half of `vendor/doomgeneric/p_map.c`.

use std::ffi::{c_int, c_uint, c_void};
use std::ptr;

use crate::doom::c_ffi::{intercept_t, line_t, mobj_t, LinedefFlag};
use crate::doom::d_player::PlayerT;
use crate::doom::m_fixed::{fixed_t, FixedMul, FRACUNIT};
use crate::doom::p_maputl::{
    openbottom, openrange, opentop, P_AproxDistance, P_LineOpening, P_PathTraverse,
    P_PointOnLineSide, PT_ADDLINES,
};
use crate::doom::r_main::R_PointToAngle2;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::tables::{finecosine, finesine, ANG180, ANG45, ANG90, ANGLETOFINESHIFT};
use crate::i_error;

use super::consts::{ST_HORIZONTAL, ST_VERTICAL};
use super::move_::try_move;

/// Fractional distance along the current path to the first blocking wall.
///
/// Set by `ptr_slide_traverse` and consumed by `slide_move`.
/// Initialised to `FRACUNIT + 1` (beyond the end of the path) before each
/// path traversal so any real hit is closer.
#[no_mangle]
pub static mut bestslidefrac: fixed_t = 0;

/// Fractional distance to the second-best (backup) blocking wall.
///
/// Stored alongside `secondslideline` so that if the primary wall cannot
/// be slid along, `slide_move` can fall back to the next candidate.
#[no_mangle]
pub static mut secondslidefrac: fixed_t = 0;

/// The linedef closest to the sliding object along its current path.
///
/// Set by `ptr_slide_traverse`; used by `slide_move` to project the
/// remaining momentum along the wall via `hit_slide_line`.
#[no_mangle]
pub static mut bestslideline: *mut line_t = ptr::null_mut();

/// Backup linedef for the second-closest blocking wall found during sliding.
#[no_mangle]
pub static mut secondslideline: *mut line_t = ptr::null_mut();

/// The map object currently performing a slide move.
///
/// Set by `slide_move` and read by `ptr_slide_traverse` and
/// `hit_slide_line`.
#[no_mangle]
pub static mut slidemo: *mut mobj_t = ptr::null_mut();

/// Remaining x-component of momentum after clipping to a slide wall.
///
/// Written by `hit_slide_line` and applied by `slide_move`.
#[no_mangle]
pub static mut tmxmove: fixed_t = 0;

/// Remaining y-component of momentum after clipping to a slide wall.
///
/// Written by `hit_slide_line` and applied by `slide_move`.
#[no_mangle]
pub static mut tmymove: fixed_t = 0;

/// `ORIG_FRICTION` (`mbf doomdef.h:286`): the vanilla friction value;
/// the icy-floor test branches on deviations from it.
const ORIG_FRICTION: c_int = 0xE800;

/// The icy-floor read of `P_HitSlideLine`, tier dispatched (F3-B item 8
/// closed the `T_Friction` window; `p_spec/friction.rs` is the engine):
///
/// * Boom (`boom p_map.c:792-800`): `!compatibility && variable_friction
///   && slidemo->player && onground && slidemo->friction > ORIG_FRICTION`
///   -- players only, the p_user `onground` static, the `T_Friction`
///   thinkers' cache.
/// * MBF (`mbf p_map.c:998-1009`): `variable_friction && slidemo->z <=
///   slidemo->floorz && P_GetFriction(slidemo, NULL) > ORIG_FRICTION` --
///   every thing, the on-demand sector fold.
///
/// At Vanilla no options latch exists, so `variable_friction` is false
/// and both arms answer "not icy" (matching the reference tiers, where
/// the ice requires the option byte too).
unsafe fn icy_floor() -> bool
{
    let variable_friction = crate::doom::p_spec::friction::variable_friction();
    if !variable_friction { return false; }

    if crate::doom::compat::queries::mbf_engine_fixes()
    {
        (*slidemo).z <= (*slidemo).floorz
            && crate::doom::p_spec::friction::get_friction(
                slidemo as *mut _,
                std::ptr::null_mut(),
            ) > ORIG_FRICTION
    }
    else
    {
        !(*slidemo).player.is_null()
            && !crate::doom::compat::demo::boom_bug_compat()
            && crate::doom::p_user::state::onground != 0
            && crate::doom::p_spec::friction::thing_friction(slidemo as *mut _) > ORIG_FRICTION
    }
}

/// Project the current `(tmxmove, tmymove)` velocity onto linedef `ld`.
///
/// Computes the component of the velocity vector that runs parallel to the
/// wall so that the next `try_move` call will slide rather than stop.
/// Handles horizontal and vertical walls as fast special cases; uses
/// trigonometry for diagonal walls.
///
/// The MBF/Boom icy floor (F2-M4-T5 + F3-B item 8, `mbf p_map.c:984-1042`):
/// when the mover stands on ice, a steep approach BOUNCES (momentum halved,
/// reflected / absorbed) instead of sliding, and `sfx_oof` plays. The
/// version dispatch is the T5 threshold itself -- at 203 the bounce
/// requires a momentum above `4*FRACUNIT` (killough 10/98: only bounce
/// if hit hard), Boom's arm is the compatibility byte. The friction
/// reads behind `icy_floor()` are the real engine since item 8 (the
/// thinkers' cache at Boom, the `P_GetFriction` fold at MBF); the
/// non-icy paths are the frozen vanilla lines.
///
/// ## Technical Details
///
/// The finetable indexing is exact-trig load-bearing: the wall angle
/// (flipped by `ANG180` on the back side) and the `deltaangle` fixup
/// (`> ANG180 -> += ANG180`) feed `finecosine`/`finesine` lookups whose
/// exact index decides the projected momentum the next tic -- a one-ulp
/// difference in either index is a movement desync. The icy arms index
/// the REFLECTED move angle instead; both write `(tmxmove, tmymove)`
/// and the else-arm keeps the wrap-before-shift order of the frozen
/// body (the mbf reference computes the icy test on the UNwrapped
/// delta).
///
/// ## On Calling
///
/// `ld` must be a valid, non-null pointer to an initialised `line_t`;
/// `slidemo`, `tmxmove`, and `tmymove` must be set by the caller
/// (`slide_move`) before this function is called. Raw fixed-point
/// momentum in/out; single-threaded sim only.
///
/// # Safety
///
/// Raw `line_t` / `mobj_t` dereferences and finetable pointer walks; see
/// On Calling.
#[doc(alias = "P_HitSlideLine")]
#[export_name = "P_HitSlideLine"]
pub unsafe extern "C" fn hit_slide_line(ld: *mut line_t)
{
    let ld = &*ld;

    // phares, killough 10/98 (mbf p_map.c:998-1009): only bounce if hit
    // hard (prevents wobbling) -- the threshold dispatch. At 203 the
    // bounce requires a momentum above `4*FRACUNIT`; Boom's arm is the
    // demo header's compatibility byte (F3-B item 3 landed the guard
    // dispatch, item 8 closed the friction read).
    let threshold_ok = if crate::doom::compat::queries::mbf_engine_fixes()
    {
        P_AproxDistance(tmxmove, tmymove) > 4 * FRACUNIT
    }
    else
    {
        !crate::doom::compat::demo::boom_bug_compat()
    };
    let icyfloor = threshold_ok && icy_floor();

    if ld.slopetype == ST_HORIZONTAL
    {
        if icyfloor && tmymove.abs() > tmxmove.abs()
        {
            S_StartSound(slidemo as *mut c_void, Sfx::Oof as c_int); // oooff!
            tmxmove /= 2; // absorb half the momentum
            tmymove = -tmymove / 2;
        }
        else
        {
            tmymove = 0; // no more movement in the Y direction
        }
        return;
    }
    if ld.slopetype == ST_VERTICAL
    {
        if icyfloor && tmxmove.abs() > tmymove.abs()
        {
            S_StartSound(slidemo as *mut c_void, Sfx::Oof as c_int); // oooff!
            tmxmove = -tmxmove / 2; // absorb half the momentum
            tmymove /= 2;
        }
        else
        {
            tmxmove = 0; // no more movement in the X direction
        }
        return;
    }

    // The wall is angled: bounce if the angle of approach is within
    // 45 degrees of head-on (phares), slide along it otherwise.
    let side = P_PointOnLineSide((*slidemo).x, (*slidemo).y, ld as *const _ as *mut _);
    let mut lineangle = R_PointToAngle2(0, 0, ld.dx, ld.dy);
    if side == 1 { lineangle = lineangle.wrapping_add(ANG180); }
    let mut moveangle = R_PointToAngle2(0, 0, tmxmove, tmymove);
    // killough 3/2/98 (boom p_map.c:1048-1052, mbf p_map.c:1083-1086):
    // "prevents sudden path reversal due to rounding error" -- the
    // upstream gate is `!demo_compatibility`, live for every Boom-format
    // demo (F2-M4-T5's ledgered delta, landed F3-B). The +10 can cross a
    // fineangle bin, so the Boom tier's diagonal-wall projection differs
    // from vanilla's here by construction; the vanilla tier keeps the
    // raw angle (goldens pin it).
    if crate::doom::compat::queries::slide_round_guard()
    {
        moveangle = moveangle.wrapping_add(10);
    }
    let mut deltaangle = moveangle.wrapping_sub(lineangle);
    let mut movelen = P_AproxDistance(tmxmove, tmymove);

    if icyfloor && deltaangle > ANG45 && deltaangle < ANG90 + ANG45
    {
        S_StartSound(slidemo as *mut c_void, Sfx::Oof as c_int); // oooff!
        moveangle = lineangle.wrapping_sub(deltaangle);
        movelen /= 2; // absorb
        let fine = (moveangle >> ANGLETOFINESHIFT) as usize;
        tmxmove = FixedMul(movelen, *finecosine.0.add(fine));
        tmymove = FixedMul(movelen, finesine[fine]);
    }
    else
    {
        if deltaangle > ANG180 { deltaangle = deltaangle.wrapping_add(ANG180); }
        let lineangle = (lineangle >> ANGLETOFINESHIFT) as usize;
        let deltaangle = (deltaangle >> ANGLETOFINESHIFT) as usize;
        let newlen = FixedMul(movelen, *finecosine.0.add(deltaangle));
        tmxmove = FixedMul(newlen, *finecosine.0.add(lineangle));
        tmymove = FixedMul(newlen, finesine[lineangle]);
    }
}

/// Path-traversal callback that finds blocking walls for slide movement.
///
/// Called by `P_PathTraverse` from `slide_move`. If the intercept is
/// not a line, the engine aborts with an error. For each blocking line the
/// fractional intercept is compared with `bestslidefrac`; closer hits
/// displace the current best and push the old best to the second slot.
///
/// Returns 1 to continue traversal (line is passable), 0 to stop.
///
/// ## Technical Details
///
/// The opening-accept predicate (`openrange >= height`, `opentop - z >=
/// height`, `openbottom - z <= 24*FRACUNIT`) and the best/second swap
/// order decide which wall the slide locks onto -- per-intercept
/// statement order is the demo-visible surface. The not-a-line case
/// reaches the `i_error!` abort, a panic-adjacent path kept at the moved
/// position unchanged.
///
/// ## On Calling
///
/// C ABI callback passed to `P_PathTraverse` by `slide_move` (retained
/// via the `PTR_SlideTraverse` export pin); never call it directly.
/// `in_` must be a valid, non-null pointer to an initialised
/// `intercept_t`; `slidemo` must point to the object being moved.
///
/// # Safety
///
/// Raw `intercept_t` / `line_t` dereferences and the `i_error!` path;
/// see On Calling.
#[doc(alias = "PTR_SlideTraverse")]
#[export_name = "PTR_SlideTraverse"]
pub unsafe extern "C" fn ptr_slide_traverse(in_: *mut intercept_t) -> c_uint
{
    let in_ = &*in_;
    if in_.isaline == 0 { i_error!("PTR_SlideTraverse: not a line?"); }
    let li = in_.d.line;
    if(*li).flags as c_int & LinedefFlag::TWOSIDED as c_int == 0 { if P_PointOnLineSide((*slidemo).x, (*slidemo).y, li) != 0 { return 1; } }
    else
    {
        P_LineOpening(li);
        if openrange >= (*slidemo).height
            && opentop - (*slidemo).z >= (*slidemo).height
            && openbottom - (*slidemo).z <= 24 * FRACUNIT
        {
            return 1;
        }
    }
    if in_.frac < bestslidefrac
    {
        secondslidefrac = bestslidefrac;
        secondslideline = bestslideline;
        bestslidefrac = in_.frac;
        bestslideline = li;
    }
    0
}

/// Move `mo` while sliding along the first wall it would otherwise hit.
///
/// Traces three leading-corner paths with `ptr_slide_traverse` to find
/// the nearest blocking wall, moves flush to it (with a small fudge
/// factor), then projects the remaining momentum along the wall via
/// `hit_slide_line` and calls `try_move` again. Falls back to a
/// "stairstep" (try pure-y then pure-x move) if no wall is found or after
/// three retries to prevent infinite loops.
///
/// ## Technical Details
///
/// The three-trace order (lead-x, trail-x/lead-y, lead-x/trail-y), the
/// `-= 0x800` wall-fudge, and the stairstep fallback ladder are all
/// statement-order demo surface: each retry consumes a trace whose
/// opening decisions can differ per tic, so any reorder changes the
/// position the next tic sees. The `hitcount == 3` cap is what keeps the
/// loop finite in vanilla; never "fix" it into a while-let.
///
/// ## On Calling
///
/// `mo` must be a valid, non-null pointer to a live `mobj_t`; map data
/// must be fully initialised. Mutates the slide statics above and drives
/// `try_move` -- single-threaded sim only.
///
/// # Safety
///
/// Raw `mobj_t` dereferences and global slide-state mutation; see On
/// Calling.
#[doc(alias = "P_SlideMove")]
#[export_name = "P_SlideMove"]
pub unsafe extern "C" fn slide_move(mo: *mut mobj_t)
{
    slidemo = mo;
    let mut hitcount = 0;

    'retry: loop
    {
        hitcount += 1;
        if hitcount == 3
        {
            // stairstep
            if try_move(mo, (*mo).x, (*mo).y + (*mo).momy) == 0 { try_move(mo, (*mo).x + (*mo).momx, (*mo).y); }
            return;
        }

        let (leadx, trailx) = if (*mo).momx > 0
        {
            ((*mo).x + (*mo).radius, (*mo).x - (*mo).radius)
        }
        else { ((*mo).x - (*mo).radius, (*mo).x + (*mo).radius) };
        let (leady, traily) = if (*mo).momy > 0
        {
            ((*mo).y + (*mo).radius, (*mo).y - (*mo).radius)
        }
        else { ((*mo).y - (*mo).radius, (*mo).y + (*mo).radius) };

        bestslidefrac = FRACUNIT + 1;

        P_PathTraverse(
            leadx,
            leady,
            leadx + (*mo).momx,
            leady + (*mo).momy,
            PT_ADDLINES,
            Some(ptr_slide_traverse),
        );
        P_PathTraverse(
            trailx,
            leady,
            trailx + (*mo).momx,
            leady + (*mo).momy,
            PT_ADDLINES,
            Some(ptr_slide_traverse),
        );
        P_PathTraverse(
            leadx,
            traily,
            leadx + (*mo).momx,
            traily + (*mo).momy,
            PT_ADDLINES,
            Some(ptr_slide_traverse),
        );

        if bestslidefrac == FRACUNIT + 1
        {
            // stairstep
            if try_move(mo, (*mo).x, (*mo).y + (*mo).momy) == 0 { try_move(mo, (*mo).x + (*mo).momx, (*mo).y); }
            return;
        }

        bestslidefrac -= 0x800;
        if bestslidefrac > 0
        {
            let newx = FixedMul((*mo).momx, bestslidefrac);
            let newy = FixedMul((*mo).momy, bestslidefrac);
            if try_move(mo, (*mo).x + newx, (*mo).y + newy) == 0 { continue 'retry; }
        }

        bestslidefrac = FRACUNIT - (bestslidefrac + 0x800);
        if bestslidefrac > FRACUNIT { bestslidefrac = FRACUNIT; }
        if bestslidefrac <= 0 { return; }
        tmxmove = FixedMul((*mo).momx, bestslidefrac);
        tmymove = FixedMul((*mo).momy, bestslidefrac);
        hit_slide_line(bestslideline);
        (*mo).momx = tmxmove;
        (*mo).momy = tmymove;
        // killough 10/98 (dsda p_map.c:2172-2179): affect the bobbing
        // momentum the same way (but not voodoo dolls -- this tree spawns
        // none). Only clamps DOWN: a slide output smaller in either axis
        // replaces the player's bob momentum component.
        let pl = (*mo).player as *mut PlayerT;
        if !pl.is_null() && (*pl).mo as *mut mobj_t == mo
        {
            if (*pl).momx.wrapping_abs() > tmxmove.wrapping_abs() {
                (*pl).momx = tmxmove;
            }
            if (*pl).momy.wrapping_abs() > tmymove.wrapping_abs() {
                (*pl).momy = tmymove;
            }
        }
        if try_move(mo, (*mo).x + tmxmove, (*mo).y + tmymove) == 0 { continue 'retry; }
        return;
    }
}

#[cfg(test)]
mod tests
{
    use crate::doom::c_ffi::{line_t, mobj_t, vertex_t};
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};
    use crate::doom::m_fixed::{fixed_t, FixedMul, FRACUNIT};
    use crate::doom::p_maputl::P_AproxDistance;
    use crate::doom::r_main::R_PointToAngle2;
    use crate::doom::tables::{finecosine, finesine, ANGLETOFINESHIFT};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::{hit_slide_line, slidemo, tmxmove, tmymove};

    /// The F3-B slide-rounding guard (killough 3/2/98, `boom p_map.c:1048-1052`):
    /// the diagonal-wall projection adds 10 to the move angle at the Boom
    /// tier and up (`slide_round_guard`), and never at Vanilla. The fixture
    /// pins the guard's OBSERVABILITY, not just its presence: the
    /// momentum/wall direction pair below is chosen so the vanilla
    /// `deltaangle` lands exactly one BAM below a fine-angle bin boundary
    /// (`deltaangle & 0x7FFFF == 0x7FFFF`, reachable per the tantoangle
    /// difference scan -- task-3 report), so the +10 shifts
    /// `finecosine[deltaangle >> ANGLETOFINESHIFT]` by one bin and the two
    /// tiers' projected momenta differ. Both outputs are additionally
    /// checked against the reference projection computed in-test from the
    /// same finetables (the dtmc differential shape), which pins the exact
    /// index arithmetic, not merely "some difference".
    #[test]
    fn slide_round_guard_moves_the_boom_projection()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe
        {
            // Wall through the origin, shallow upward slope: SlopeDiv
            // (10944<<3)/(65536>>8) = 342 -> lineangle = tantoangle[342].
            let mut v1: Box<vertex_t> = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t> = Box::new(std::mem::zeroed());
            let mut line: Box<line_t> = Box::new(std::mem::zeroed());
            v1.x = 0;
            v1.y = 0;
            v2.x = 0x10000;
            v2.y = 10944;
            line.v1 = &mut *v1;
            line.v2 = &mut *v2;
            line.dx = 0x10000;
            line.dy = 10944;
            line.slopetype = 2; // ST_POSITIVE: a diagonal wall (the guarded arm).

            // Momentum direction: SlopeDiv (1696<<3)/(65536>>8) = 53 ->
            // moveangle = tantoangle[53]. The (342, 53) delta is the
            // near-wrap pair.
            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());
            mo.x = 0;
            mo.y = -FRACUNIT; // front side (side 0): no ANG180 flip.
            mo.z = 0;
            mo.floorz = 0;

            let ld = &mut *line;
            let mut run = |out: &mut (fixed_t, fixed_t)|
            {
                tmxmove = 0x10000;
                tmymove = 1696;
                slidemo = &mut *mo;
                hit_slide_line(ld as *mut line_t);
                *out = (tmxmove, tmymove);
            };

            // Vanilla: the raw projection.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut vanilla_out = (0, 0);
            run(&mut vanilla_out);

            // Boom (fixes byte 0): the guarded projection.
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, BoomOptions::default());
            let mut boom_out = (0, 0);
            run(&mut boom_out);

            // Restore the session defaults before any assert can panic.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();

            // The reference projections from the same finetables.
            let lineangle = R_PointToAngle2(0, 0, line.dx, line.dy);
            let moveangle = R_PointToAngle2(0, 0, 0x10000, 1696);
            let movelen = P_AproxDistance(0x10000, 1696);
            let project = |guard: bool| -> (fixed_t, fixed_t)
            {
                let a = if guard { moveangle.wrapping_add(10) } else { moveangle };
                let mut deltaangle = a.wrapping_sub(lineangle);
                if deltaangle > crate::doom::tables::ANG180 { deltaangle = deltaangle.wrapping_add(crate::doom::tables::ANG180); }
                let li = (lineangle >> ANGLETOFINESHIFT) as usize;
                let di = (deltaangle >> ANGLETOFINESHIFT) as usize;
                let newlen = FixedMul(movelen, *finecosine.0.add(di));
                (FixedMul(newlen, *finecosine.0.add(li)), FixedMul(newlen, finesine[li]))
            };

            // The fixture is a genuine crossing pair: within 10 BAM of the
            // bin boundary, so the guard shifts the cosine index.
            assert!(
                (moveangle.wrapping_sub(lineangle) & 0x7FFFF) >= 0x80000 - 10,
                "fixture must sit on a fine-angle bin boundary"
            );
            assert_eq!(vanilla_out, project(false), "vanilla keeps the raw angle");
            assert_eq!(boom_out, project(true), "boom applies the +10 guard");
            assert_ne!(vanilla_out, boom_out, "the guard is observable on this pair");
        }
    }
}
