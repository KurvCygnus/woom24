//! The mbf21 tagged side scrollers (line specials 1024/1025/1026): the
//! map-load spawn arm and the control-side-scroller thinker -- the dsda
//! `dsda/scroll.c` side-scroller half (F3-C C3-T6). The static (no
//! control-sector) form is Boom's type-255 sidedef-offset scroller applied
//! to every linedef sharing the control line's tag, at speed/8; the
//! displacement (1025) and accelerative (1026) forms react to the control
//! sector's height changes (`mbf21/docs/spec.md:32-54`).
//!
//! This is a focused mechanism file (the F10 per-mechanism anatomy): the
//! only thinker type on this tree's scroll surface is the side scroller.
//! Boom's generalized scroller family (types 250-255) and the
//! floor-carry/ceiling/thruster variants are NOT ported -- their spawn
//! ladder (`P_SpawnCompatibleScroller`'s switch) has no other arm on this
//! tree, so the 1024-1026 case lands here instead of inside a not-yet-
//! existing ladder. Texture-only: none of the three specials moves things
//! (the `SCROLL_STATIC/PLAYER/MONSTER` carry flags are zdoom-surface and
//! never set by this arm), so no `MIF_SCROLLING` writes exist here.

use std::ffi::c_int;
use std::ptr;

use crate::doom::m_fixed::{fixed_t, FixedMul};
use crate::doom::p_setup::{lines, numlines, sectors, sides};
use crate::doom::p_tick::{thinker_t, P_AddThinker};
use crate::doom::z_zone::{PU_LEVSPEC, Z_Malloc};
use crate::i_error;

/// The mbf21 tagged-scroller specials (`dsda p_spec.c:3809` case label).
const TAG_SCROLL_STATIC: c_int = 1024;
const TAG_SCROLL_DISPLACEMENT: c_int = 1025;
const TAG_SCROLL_ACCELERATIVE: c_int = 1026;

/// `control_scroll_t` (`dsda/scroll.h:53-61`): the side scroller thinker --
/// the embedded thinker plus the base speed pair, the affected side, the
/// control sector and the displacement/accel state. `scroll_t.flags` is
/// omitted: the 1024-1026 arm always passes 0 (`dsda p_spec.c:3825`),
/// which routes `dsda_UpdateSideScrollerPosition` to the plain
/// `textureoffset`/`rowoffset` pair (`dsda/scroll.c:28-33`) -- the zdoom
/// top/mid/bottom split is unreachable from this spawn.
#[repr(C)]
pub struct control_scroll_t
{
    /// The embedded thinker structure.
    pub thinker: thinker_t,
    /// The base per-tic scroll speed, x (fixed): the control line's first
    /// sidedef x-offset negated, divided by 8.
    pub dx: fixed_t,
    /// The base per-tic scroll speed, y (fixed): the row offset divided by
    /// 8 (NOT negated).
    pub dy: fixed_t,
    /// The affected side index (the destination line's first sidedef).
    pub affectee: c_int,
    /// The control sector index for the displacement/accelerative forms,
    /// -1 for the static 1024 (`dsda p_spec.c:3815-3816`).
    pub control: c_int,
    /// Last-seen `floorheight + ceilingheight` of the control sector
    /// (`dsda/scroll.c:369-378` -- seeded at spawn, subtracted per tic).
    pub last_height: fixed_t,
    /// The velocity actually applied this tic (the accelerative integral).
    pub vdx: fixed_t,
    pub vdy: fixed_t,
    /// The accelerative flag (special 1026 only, `dsda p_spec.c:3817-3818`).
    pub accel: c_int,
}

/// One decode outcome of the spawn walk (the pure half of dsda's
/// case 1024-1026, `p_spec.c:3809-3822`), split out so the WAD-input guards
/// are testable without a level load (the C2 `excess_args_probe` shape).
pub enum ScrollPlan
{
    /// Not a tagged scroller -- skip.
    NotApplicable,
    /// `special_args[0] == 0` -- the reference aborts
    /// (`I_Error("Line %d is missing a tag!", i)`, dsda
    /// `p_spec.c:3812-3813`): a load-time fatal, not a skip.
    MissingTag,
    /// Spawn one `control_scroll_t` per destination line.
    Spawn
    {
        /// The control sector index for 1025/1026 (-1 for 1024).
        control: c_int,
        /// The accelerative flag (1026 only).
        accel: c_int,
        /// The tag the destination lines share.
        tag: c_int,
    },
}

/// The pure decode of one line:
///
/// ```c
/// if (l->special_args[0] == 0) I_Error("Line %d is missing a tag!", i);
/// if (special > 1024) control = sides[*l->sidenum].sector->iSectorID;
/// if (special == 1026) accel = 1;
/// ```
///
/// `tag` is the line's tag (dsda's doom-format `special_args[0]` == `id`
/// == tag), `control_sector` the front sidedef's sector index. The speed
/// pair (`dx = -textureoffset / 8; dy = rowoffset / 8`, `:3821-3822`) is
/// the caller's read off the side record and stays there -- the plan only
/// classifies.
pub fn tagged_scroller_plan(special: c_int, tag: c_int, control_sector: c_int) -> ScrollPlan
{
    if special != TAG_SCROLL_STATIC
        && special != TAG_SCROLL_DISPLACEMENT
        && special != TAG_SCROLL_ACCELERATIVE
    {
        return ScrollPlan::NotApplicable;
    }

    if tag == 0
    {
        return ScrollPlan::MissingTag;
    }

    ScrollPlan::Spawn
    {
        control: if special > TAG_SCROLL_STATIC { control_sector } else { -1 },
        accel: (special == TAG_SCROLL_ACCELERATIVE) as c_int,
        tag,
    }
}

/// The map-load spawn arm: one `control_scroll_t` per destination line, in
/// destination-line order (`dsda p_spec.c:3823-3825`:
/// `FIND_LINES(id_p, tag) if (*id_p != i)
/// dsda_AddControlSideScroller(dx, dy, control, lines[*id_p].sidenum[0],
/// accel, 0)`). Called from [`super::spawn::spawn_specials`] at dsda's
/// `P_SpawnScrollers` slot (after the sector-special sweep, before the
/// friction thinkers), gated by `mbf21_tag_scrollers()`.
///
/// # Safety
///
/// The map arrays (`lines`/`sides`/`sectors` + counts) must be loaded.
pub unsafe fn add_tagged_scrollers()
{
    if !crate::doom::compat::queries::mbf21_tag_scrollers()
    {
        return;
    }

    for i in 0..numlines
    {
        let l = lines.offset(i as isize);
        let special = (*l).special as c_int;

        // The control line's own first sidedef supplies the speed pair AND
        // (for 1025/1026) the control sector (`dsda p_spec.c:3815-3822`).
        let control_line_side = (*l).sidenum[0] as c_int;

        if control_line_side < 0
        {
            // The reference indexes `sides[-1]` here (UB) when the control
            // line has no front sidedef; this port refuses the spawn for
            // that WAD-authored shape instead (documented UB pocket, no
            // in-range behavior change).
            continue;
        }

        let side = sides.offset(control_line_side as isize);
        let control_sector =
            (*side).sector.offset_from(sectors) as c_int;

        match tagged_scroller_plan(special, (*l).tag as c_int, control_sector)
        {
            ScrollPlan::NotApplicable => continue,
            ScrollPlan::MissingTag =>
            {
                // The reference's load-time abort (dsda
                // `p_spec.c:3812-3813`), message byte-exact. One of the
                // load-time fatal family (the four-startup-I_Error
                // precedent).
                i_error!("Line {} is missing a tag!", i);
            }
            ScrollPlan::Spawn { control, accel, .. } =>
            {
                // `dx = -textureoffset / 8; dy = rowoffset / 8` (`:3821-
                // 3822`) -- the spec's "speed divided by 8" fine-grained
                // control; C division semantics (negate, then truncate
                // toward zero), which the Rust operator reproduces.
                let speed_x = -(*side).textureoffset / 8;
                let speed_y = (*side).rowoffset / 8;

                for j in 0..numlines
                {
                    if j == i { continue; }

                    let dest = lines.offset(j as isize);

                    if (*dest).tag as c_int != (*l).tag as c_int { continue; }

                    let dest_side = (*dest).sidenum[0] as c_int;

                    if dest_side < 0 { continue; }

                    add_control_side_scroller(speed_x, speed_y, control, dest_side, accel);
                }
            }
        }
    }
}

/// `dsda_AddControlSideScroller` (`dsda/scroll.c:390-408`): allocate at
/// `PU_LEVSPEC`, register the thinker, then fill. Spawn order is
/// demo-relevant (thinkers run in insertion order); the call slot in
/// [`super::spawn::spawn_specials`] preserves the reference's
/// scrollers-before-friction order.
unsafe fn add_control_side_scroller(dx: fixed_t, dy: fixed_t, control: c_int, affectee: c_int, accel: c_int)
{
    let s = Z_Malloc(
        std::mem::size_of::<control_scroll_t>() as c_int,
        PU_LEVSPEC,
        ptr::null_mut(),
    ) as *mut control_scroll_t;

    P_AddThinker(&mut (*s).thinker);

    // SAFETY: the transmute is the friction-thinker pattern -- the
    // callback is reached only through the thinker dispatch, which hands
    // back exactly this pointer type.
    (*s).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut control_scroll_t),
        unsafe extern "C" fn(*mut std::ffi::c_void),
    >(t_control_side_scroller));

    // `dsda_InitScroller` + `dsda_InitControlScroller`
    // (`dsda/scroll.c:361-378`): the control seed reads the control
    // sector's CURRENT height sum; the applied velocity starts at zero.
    (*s).dx = dx;
    (*s).dy = dy;
    (*s).affectee = affectee;
    (*s).accel = accel;
    (*s).vdx = 0;
    (*s).vdy = 0;
    (*s).control = control;
    (*s).last_height = 0;

    if control != -1
    {
        let sec = sectors.offset(control as isize);
        (*s).last_height = (*sec).floorheight + (*sec).ceilingheight;
    }
}

/// `dsda_UpdateControlSideScroller` = `dsda_UpdateControlScroller` +
/// `dsda_UpdateSideScrollerPosition` (`dsda/scroll.c:117-150`): derive the
/// tic's velocity, then add it to the side's texture offsets.
///
/// The control half: `delta = (floorheight + ceilingheight) -
/// last_height; last_height = height; dx = FixedMul(dx, delta)` -- the
/// displacement form scales the speed by the height change (fixed-point,
/// so a height change of one whole unit scales by FRACUNIT); the
/// accelerative form ACCUMULATES (`vdx += dx`) instead of overwriting.
/// The static form (control == -1) applies the base speed every tic.
///
/// # Safety
///
/// Called through the thinker dispatch only; the map must be live.
unsafe extern "C" fn t_control_side_scroller(s: *mut control_scroll_t)
{
    let mut dx = (*s).dx;
    let mut dy = (*s).dy;

    if (*s).control != -1
    {
        let sec = sectors.offset((*s).control as isize);
        let height = (*sec).floorheight + (*sec).ceilingheight;
        let delta = height - (*s).last_height;

        (*s).last_height = height;

        dx = FixedMul(dx, delta);
        dy = FixedMul(dy, delta);
    }

    if (*s).accel != 0
    {
        (*s).vdx += dx;
        (*s).vdy += dy;
    }
    else
    {
        (*s).vdx = dx;
        (*s).vdy = dy;
    }

    // `dsda_UpdateSideScrollerPosition` (`dsda/scroll.c:23-40`), flags == 0.
    if (*s).vdx == 0 && (*s).vdy == 0 { return; }

    let side = sides.offset((*s).affectee as isize);
    (*side).textureoffset += (*s).vdx;
    (*side).rowoffset += (*s).vdy;
}

#[cfg(test)]
mod tests
{


    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_mbf_demo_state, MbfDemoState};
    use crate::doom::c_ffi::{line_t, sector_t, side_t};
    use crate::doom::m_fixed::FRACUNIT;
    use crate::doom::p_setup::numsectors;
    use crate::doom::p_tick::thinkercap;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::*;

    /// Latch the mbf21 tier with an all-clear comp row (the map-feature
    /// queries are tier-keyed, so the comp bytes are irrelevant to them).
    fn latch_mbf21_clear()
    {
        set_live_complevel(Complevel::Mbf21);
        latch_mbf_demo_state(MbfDemoState::default());
    }

    /// The pure decode table: 1024 is static (control -1, no accel), 1025
    /// is displacement (control = the front sector), 1026 is accelerative,
    /// anything else is NotApplicable, and tag 0 is the MissingTag abort
    /// for all three.
    #[test]
    fn tagged_scroller_plan_decodes_the_three_specials()
    {
        for (special, control, accel) in [(1024, -1, 0), (1025, 3, 0), (1026, 3, 1)]
        {
            match tagged_scroller_plan(special, 7, 3)
            {
                ScrollPlan::Spawn { control: c, accel: a, tag } =>
                {
                    assert_eq!(c, control, "special {special} control");
                    assert_eq!(a, accel, "special {special} accel");
                    assert_eq!(tag, 7);
                }
                _ => panic!("special {special} must decode to Spawn"),
            }
        }

        assert!(matches!(tagged_scroller_plan(255, 7, 3), ScrollPlan::NotApplicable));
        assert!(matches!(tagged_scroller_plan(48, 7, 3), ScrollPlan::NotApplicable));

        for special in [1024, 1025, 1026]
        {
            assert!(matches!(
                tagged_scroller_plan(special, 0, 3),
                ScrollPlan::MissingTag
            ));
        }
    }

    /// The thinker semantics over fabricated map arrays: the static form
    /// adds the base speed per tic; the displacement form scales by the
    /// control sector's height delta; the accelerative form accumulates; a
    /// zero-velocity tic writes nothing.
    #[test]
    fn control_side_scroller_thinker_semantics()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut sector_box: Box<[sector_t; 2]> =
            unsafe { Box::new(std::mem::zeroed::<[sector_t; 2]>()) };
        let mut side_box: Box<[side_t; 1]> =
            unsafe { Box::new(std::mem::zeroed::<[side_t; 1]>()) };

        let sectors_saved = unsafe { std::ptr::addr_of!(sectors).read() };
        let numsectors_saved = unsafe { numsectors };
        let sides_saved = unsafe { std::ptr::addr_of!(sides).read() };

        unsafe
        {
            sectors = sector_box.as_mut_ptr();
            numsectors = 2;
            sides = side_box.as_mut_ptr();

            // The static form: vdx follows dx verbatim, per tic.
            let mut s: control_scroll_t = std::mem::zeroed();
            s.dx = 2 * FRACUNIT;
            s.dy = -(FRACUNIT / 4);
            s.affectee = 0;
            s.control = -1;

            t_control_side_scroller(&mut s);
            assert_eq!(s.vdx, 2 * FRACUNIT);
            assert_eq!(s.vdy, -(FRACUNIT / 4));
            assert_eq!((*sides).textureoffset, 2 * FRACUNIT);
            assert_eq!((*sides).rowoffset, -(FRACUNIT / 4));

            t_control_side_scroller(&mut s);
            assert_eq!(
                (*sides).textureoffset,
                4 * FRACUNIT,
                "static accumulates the offset per tic"
            );

            // The displacement form: the tic's velocity is the base speed
            // scaled by the control sector's FIXED-point height delta.
            let mut d: control_scroll_t = std::mem::zeroed();
            d.dx = FRACUNIT;
            d.dy = 0;
            d.affectee = 0;
            d.control = 1;
            sector_box[1].floorheight = 8 * FRACUNIT;
            sector_box[1].ceilingheight = 128 * FRACUNIT;
            d.last_height = 136 * FRACUNIT; // seed == current: zero delta

            t_control_side_scroller(&mut d);
            assert_eq!(d.vdx, 0, "zero delta: no displacement");
            assert_eq!((*sides).textureoffset, 4 * FRACUNIT, "zero delta writes nothing");

            // Raise the floor by 2 units: delta = +2*FRACUNIT (fixed), so
            // vdx = FixedMul(FRACUNIT, 2*FRACUNIT) = 2*FRACUNIT.
            sector_box[1].floorheight = 10 * FRACUNIT;
            t_control_side_scroller(&mut d);
            assert_eq!(d.vdx, 2 * FRACUNIT, "displacement scales by the height delta");
            assert_eq!((*sides).textureoffset, 6 * FRACUNIT);

            // Lower back below the seed: negative delta displaces negative.
            sector_box[1].floorheight = 8 * FRACUNIT;
            t_control_side_scroller(&mut d);
            assert_eq!(d.vdx, -2 * FRACUNIT);
            assert_eq!((*sides).textureoffset, 4 * FRACUNIT);

            // The accelerative form: each tic's delta ADDS into vdx (the
            // integral grows) instead of overwriting -- two successive
            // 2-unit raises integrate to twice the base speed.
            let mut a: control_scroll_t = std::mem::zeroed();
            a.dx = FRACUNIT;
            a.dy = 0;
            a.affectee = 0;
            a.control = 1;
            a.accel = 1;
            a.last_height = 136 * FRACUNIT;
            sector_box[1].floorheight = 10 * FRACUNIT;

            t_control_side_scroller(&mut a);
            sector_box[1].floorheight = 12 * FRACUNIT;
            t_control_side_scroller(&mut a);
            assert_eq!(a.vdx, 4 * FRACUNIT, "accelerative integrates two equal deltas");

            // Lowering back below the seed subtracts from the integral;
            // the cancelled-out tic writes nothing (the zero-velocity
            // apply guard).
            sector_box[1].floorheight = 8 * FRACUNIT;
            t_control_side_scroller(&mut a);
            assert_eq!(a.vdx, 0, "the negative delta subtracts from the integral");
            assert_eq!(
                (*sides).textureoffset,
                10 * FRACUNIT,
                "the cancelled-out tic writes nothing"
            );
        }

        // Restore the map globals (leave no trace).
        unsafe
        {
            sectors = sectors_saved;
            numsectors = numsectors_saved;
            sides = sides_saved;
        }
    }

    /// The spawn walk over fabricated lines: below the tier nothing spawns
    /// (the lower-tier freeze pin), at mbf21 one destination thinker spawns
    /// with the divided speed pair, the static control and the destination
    /// side. The control line itself is excluded (`*id_p != i`).
    #[test]
    fn tag_scrollers_spawn_at_the_tier_and_stay_frozen_below_it()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut line_box: Box<[line_t; 2]> =
            unsafe { Box::new(std::mem::zeroed::<[line_t; 2]>()) };
        let mut side_box: Box<[side_t; 2]> =
            unsafe { Box::new(std::mem::zeroed::<[side_t; 2]>()) };
        let mut sector_box: Box<[sector_t; 2]> =
            unsafe { Box::new(std::mem::zeroed::<[sector_t; 2]>()) };

        let lines_saved = unsafe { std::ptr::addr_of!(lines).read() };
        let numlines_saved = unsafe { numlines };
        let sides_saved = unsafe { std::ptr::addr_of!(sides).read() };
        let sectors_saved = unsafe { std::ptr::addr_of!(sectors).read() };
        let numsectors_saved = unsafe { numsectors };

        unsafe
        {
            lines = line_box.as_mut_ptr();
            numlines = 2;
            sides = side_box.as_mut_ptr();
            sectors = sector_box.as_mut_ptr();
            numsectors = 2;

            (*lines.offset(0)).special = 1024;
            (*lines.offset(0)).tag = 9;
            (*lines.offset(0)).sidenum = [0, -1];
            (*lines.offset(1)).special = 0;
            (*lines.offset(1)).tag = 9;
            (*lines.offset(1)).sidenum = [1, -1];
            (*sides.offset(0)).textureoffset = 32 * FRACUNIT;
            (*sides.offset(0)).rowoffset = 8 * FRACUNIT;

            // Vanilla: the walk declines entirely (no thinker -- the cap
            // stays self-linked).
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            assert!(!crate::doom::compat::queries::mbf21_tag_scrollers());
            add_tagged_scrollers();
            assert_eq!((*sides.offset(1)).textureoffset, 0, "vanilla: no scroller ever ran");

            // mbf21: the walk spawns (the zone heap + thinker caps boot
            // once for the suite).
            latch_mbf21_clear();
            crate::doom::p_enemy::mbf21::test_support::boot_spawn_engine_once();

            let cap_before = thinkercap.prev;
            add_tagged_scrollers();
            assert!(
                !std::ptr::eq(cap_before, thinkercap.prev),
                "mbf21 spawned the destination scroller"
            );

            // The freshest thinker is the scroller: it reads the divided
            // speed, the static control and the destination side.
            let scroller = thinkercap.prev as *mut control_scroll_t;
            assert_eq!((*scroller).dx, -4 * FRACUNIT, "speed_x is the negated offset / 8");
            assert_eq!((*scroller).dy, FRACUNIT, "speed_y is the offset / 8");
            assert_eq!((*scroller).control, -1, "1024 is the static form");
            assert_eq!((*scroller).affectee, 1, "the destination side is scrolled");

            // Run it through the dispatch function pointer: the side moves
            // by the base speed.
            let acp1 = (*scroller).thinker.function.acp1.unwrap();
            acp1(scroller as *mut std::ffi::c_void);
            assert_eq!((*sides.offset(1)).textureoffset, -4 * FRACUNIT);
            assert_eq!((*sides.offset(1)).rowoffset, FRACUNIT);
        }

        // Restore (leave no trace).
        unsafe
        {
            lines = lines_saved;
            numlines = numlines_saved;
            sides = sides_saved;
            sectors = sectors_saved;
            numsectors = numsectors_saved;
        }
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
