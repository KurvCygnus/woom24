//! Boom generalized scrollers (line specials 250-255 and the 245-249 /
//! 214-218 displacement/accelerative forms): decode, spawn, and the
//! `T_Scroll` thinker.
//!
//! ## Scope
//!
//! The decode and carry predicate are pure; the spawn arm is the
//! map-load half and the thinker is the per-tic half. The side and wall
//! texture-offset arms are modeled; the floor/ceiling texture offsets are
//! not (the runtime sector type has no plane-offset fields and the
//! renderer has no consumer yet), so those thinkers are spawned for
//! order/state parity but their visual offsets are a recorded gap. Carry
//! is the simulation-visible arm (it moves mobjs, so it is covered by the
//! per-tic differential hash).
//!
//! Boom's carry membership walks the sector's `touching_thinglist`
//! (`msecnode_t`), so boundary-straddling things receive the carry
//! exactly as in the reference. Floor/ceiling texture offsets remain the
//! visual-only gap noted above.

use crate::doom::c_ffi::{line_t, sector_t, side_t};
use crate::doom::compat::queries;
use crate::doom::info::{MF_NOCLIP, MF_NOGRAVITY};
use crate::doom::m_fixed::{fixed_t, FixedDiv, FixedMul, FRACUNIT};
use crate::doom::p_map::secnodes::msecnode_t;
use crate::doom::p_setup::{lines, numlines, sectors, sides};
use crate::doom::p_spec::P_FindSectorFromLineTag;
use crate::doom::p_tick::{thinker_t, P_AddThinker};
use crate::doom::tables::{finesine, tantoangle, ANG90, ANGLETOFINESHIFT};
use crate::doom::z_zone::{PU_LEVSPEC, Z_Malloc};
use std::ffi::{c_int, c_void};
use std::ptr;

/// `SCROLL_SHIFT` (`boom p_spec.c:2629`): the linedef delta is shifted
/// right five bits to get the per-tic scroll speed.
pub const SCROLL_SHIFT: u32    = 5;

/// `CARRYFACTOR` (`boom p_spec.c:2634`): `FRACUNIT * 3 / 32`, scaling a
/// floor scroll into the momentum added to carried things.
pub const CARRYFACTOR: fixed_t = FRACUNIT * 3 / 32;

/// One scroll kind in Boom's `scroll_e`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoomScrollKind
{
    Ceiling,
    Floor,
    Carry,
    Side,
    /// Special 254: rotate the line delta against each tagged line's
    /// direction before adding a side scroller.
    WallTag
}

/// One scroller to spawn (the pure form of Boom's `Add_Scroller` call).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BoomScrollSpec
{
    pub kind: BoomScrollKind,
    pub dx: fixed_t,
    pub dy: fixed_t,
    /// True for the 245-249/214-218 control-sector forms.
    pub control: bool,
    /// True for the 214-218 accelerative forms.
    pub accel: bool
}

/// The decode outcome for one linedef.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoomScrollerPlan
{
    None,
    One(BoomScrollSpec),
    /// Special 253 emits the floor and carry scrollers as a pair.
    FloorAndCarry { floor: BoomScrollSpec, carry: BoomScrollSpec }
}

/// Decode one Boom scroller linedef.
///
/// `line_dx`/`line_dy` are `line_t.dx`/`line_t.dy`; `side_textureoffset`
/// and `side_rowoffset` are the first sidedef's offsets (special 255).
pub fn boom_scroller_plan(
    special: c_int,
    line_dx: fixed_t,
    line_dy: fixed_t,
    side_textureoffset: fixed_t,
    side_rowoffset: fixed_t
) -> BoomScrollerPlan
{
    let (base, control, accel) =
        match special
        {
            245..=249 => (special + (250 - 245), true, false),
            214..=218 => (special + (250 - 214), true, true),
            250..=255 => (special, false, false),
            _ => return BoomScrollerPlan::None
        };
    let dx                     = line_dx >> SCROLL_SHIFT;
    let dy                     = line_dy >> SCROLL_SHIFT;
    let floor                  = BoomScrollSpec
    {
        kind: BoomScrollKind::Floor,
        dx: -dx,
        dy,
        control,
        accel
    };
    let ceiling                = BoomScrollSpec
    {
        kind: BoomScrollKind::Ceiling,
        dx: -dx,
        dy,
        control,
        accel
    };
    let carry                  =
        BoomScrollSpec
        {
            kind: BoomScrollKind::Carry,
            dx: FixedMul(dx, CARRYFACTOR),
            dy: FixedMul(dy, CARRYFACTOR),
            control,
            accel
        };

    match base
    {
        250 => BoomScrollerPlan::One(ceiling),
        251 => BoomScrollerPlan::One(floor),
        252 => BoomScrollerPlan::One(carry),
        253 => BoomScrollerPlan::FloorAndCarry { floor, carry },
        254 => BoomScrollerPlan::One(BoomScrollSpec
        {
            kind: BoomScrollKind::WallTag,
            dx,
            dy,
            control,
            accel
        }),
        255 => BoomScrollerPlan::One(BoomScrollSpec
        {
            kind: BoomScrollKind::Side,
            dx: -side_textureoffset,
            dy: side_rowoffset,
            control,
            accel
        }),
        _ => BoomScrollerPlan::None
    }
}

/// Boom's carry predicate (`boom p_spec.c:2588-2597`):
/// not `MF_NOCLIP`, and on the floor (not floating / above the floor)
/// or below the water height.
pub fn carry_eligible(flags: i64, z: fixed_t, floorheight: fixed_t, waterheight: fixed_t) -> bool
{
    let noclip   = flags & MF_NOCLIP != 0;
    let floating = flags & MF_NOGRAVITY != 0;

    !noclip && (!(floating || z > floorheight) || z < waterheight)
}

/// `T_Scroll`'s kind tags; kept as `c_int` because this struct is
/// allocated in the zone and never crosses the C ABI as a Rust enum.
const KIND_CEILING: c_int = 0;

const KIND_FLOOR: c_int   = 1;

const KIND_CARRY: c_int   = 2;

const KIND_SIDE: c_int    = 3;

/// The Boom scroller thinker (`scroll_t` in Boom's `p_spec.c`), reduced to
/// the fields consumed by this port. `flags` and the height/width fields
/// are omitted: the 250-255/245-249/214-218 arms never set them.
#[repr(C)]
pub struct boom_scroll_t
{
    pub thinker: thinker_t,
    pub kind: c_int,
    pub dx: fixed_t,
    pub dy: fixed_t,
    pub affectee: c_int,
    pub control: c_int,
    pub accel: c_int,
    pub last_height: fixed_t,
    pub vdx: fixed_t,
    pub vdy: fixed_t
}

/// `Add_Scroller` (`boom p_spec.c:2642-2664`): allocate a thinker, append it
/// at the list tail, then fill it. Spawn order is demo-relevant: the caller
/// walks lines in index order exactly like `P_SpawnScrollers`.
///
/// # Safety
///
/// The map arrays must be loaded and the zone initialized.
unsafe fn add_scroller(
    kind: c_int,
    dx: fixed_t,
    dy: fixed_t,
    control: c_int,
    affectee: c_int,
    accel: c_int
)
{
    let s = Z_Malloc(
        std::mem::size_of::<boom_scroll_t>() as c_int,
        PU_LEVSPEC,
        ptr::null_mut()
    ) as *mut boom_scroll_t;

    P_AddThinker(&mut (*s).thinker);

    // SAFETY: the transmute is the friction/control-scroll pattern; the
    // dispatcher hands the callback exactly this pointer type.
    (*s).thinker.function.acp1 = 
        Some(
            core::mem::transmute::<
                unsafe extern "C" fn(*mut boom_scroll_t),
                unsafe extern "C" fn(*mut c_void)
            >(t_scroll)
        );

    (*s).kind =        kind;
    (*s).dx =          dx;
    (*s).dy =          dy;
    (*s).affectee =    affectee;
    (*s).control =     control;
    (*s).accel =       accel;
    (*s).vdx =         0;
    (*s).vdy =         0;
    (*s).last_height = 0;

    if control != -1
    {
        let sec = sectors.offset(control as isize);

        (*s).last_height = (*sec).floorheight + (*sec).ceilingheight;
    }
}

/// `Add_WallScroller` (`boom p_spec.c:2666-2685`): rotate the control-line
/// delta into the destination wall's frame, then add a side scroller.
///
/// # Safety
///
/// `line` must be a valid map line and its first sidedef usable.
unsafe fn add_wall_scroller(
    dx: fixed_t,
    dy: fixed_t,
    line: *mut line_t,
    control: c_int,
    accel: c_int
)
{
    let mut x = (*line).dx.wrapping_abs();
    let mut y = (*line).dy.wrapping_abs();

    if y > x { std::mem::swap(&mut x, &mut y); }

    // `DBITS` is the slope-bit shift (`tables.h`; r_main::dtmc::DBITS); the
    // angle index is the same 45-degree-index contract as `R_PointToDist`.
    const DBITS: u32 = 5;
    let index        = ((tantoangle[(FixedDiv(y, x) >> DBITS) as usize] as u32 + ANG90)
        >> ANGLETOFINESHIFT) as usize;
    let d            = FixedDiv(x, finesine[index]);

    x = -FixedDiv(FixedMul(dy, (*line).dy) + FixedMul(dx, (*line).dx), d);
    y = -FixedDiv(FixedMul(dx, (*line).dy) - FixedMul(dy, (*line).dx), d);

    let side = (*line).sidenum[0] as c_int;

    if side < 0 { return; }

    add_scroller(KIND_SIDE, x, y, control, side, accel);
}

/// `Add_Scroller`'s tagged-sector loop (`boom p_spec.c:2690-2700`): spawn
/// one thinker per sector carrying the line's tag, in sector order.
///
/// # Safety
///
/// The map arrays must be loaded.
unsafe fn add_tagged_sector_scrollers(
    line: *mut line_t,
    kind: c_int,
    dx: fixed_t,
    dy: fixed_t,
    control: c_int,
    accel: c_int
)
{
    let mut secnum: c_int = -1;

    loop
    {
        secnum = P_FindSectorFromLineTag(line, secnum);

        if secnum < 0 { break; }

        add_scroller(kind, dx, dy, control, secnum, accel);
    }
}

/// The map-load spawn arm (`P_SpawnScrollers`, `boom p_spec.c:2687-2766`).
///
/// Called from [`super::spawn::spawn_specials`] at the reference's
/// scrollers-before-friction slot. The tier gate is
/// `generalized_specials()` (Boom+), matching the feature table.
///
/// # Safety
///
/// The map arrays (`lines`/`sides`/`sectors` + counts) must be loaded.
pub unsafe fn spawn_boom_scrollers()
{
    if !queries::generalized_specials() { return; }

    for i in 0..numlines
    {
        let line       = lines.offset(i as isize);
        let special    = (*line).special as c_int;
        let side_index = (*line).sidenum[0] as c_int;

        if side_index < 0 { continue; }

        let side        = sides.offset(side_index as isize);
        let plan        = boom_scroller_plan(
            special,
            (*line).dx,
            (*line).dy,
            (*side).textureoffset,
            (*side).rowoffset
        );
        let control_for = |
            control: bool
        | -> c_int 
        {
            if control { (*side).sector.offset_from(sectors) as c_int }
            else { -1 }
        };

        match plan
        {
            BoomScrollerPlan::None => {}
            BoomScrollerPlan::One(spec) =>
            {
                let control = control_for(spec.control);
                match spec.kind
                {
                    BoomScrollKind::WallTag =>
                    {
                        for j in 0..numlines
                        {
                            if j == i { continue; }
                            let dest = lines.offset(j as isize);
                            if (*dest).tag != (*line).tag { continue; }
                            add_wall_scroller(spec.dx, spec.dy, dest, control, spec.accel as c_int);
                        }
                    }
                    BoomScrollKind::Side =>
                    {
                        add_scroller(KIND_SIDE, spec.dx, spec.dy, control, side_index, spec.accel as c_int);
                    }
                    BoomScrollKind::Ceiling =>
                    {
                        add_tagged_sector_scrollers(line, KIND_CEILING, spec.dx, spec.dy, control, spec.accel as c_int);
                    }
                    BoomScrollKind::Floor =>
                    {
                        add_tagged_sector_scrollers(line, KIND_FLOOR, spec.dx, spec.dy, control, spec.accel as c_int);
                    }
                    BoomScrollKind::Carry =>
                    {
                        add_tagged_sector_scrollers(line, KIND_CARRY, spec.dx, spec.dy, control, spec.accel as c_int);
                    }
                }
            }
            BoomScrollerPlan::FloorAndCarry { floor, carry } =>
            {
                // The reference emits the floor scroller first, then the
                // carry scroller (`boom p_spec.c:2705-2716`).
                add_tagged_sector_scrollers(
                    line,
                    KIND_FLOOR,
                    floor.dx,
                    floor.dy,
                    control_for(floor.control),
                    floor.accel as c_int
                );
                add_tagged_sector_scrollers(
                    line,
                    KIND_CARRY,
                    carry.dx,
                    carry.dy,
                    control_for(carry.control),
                    carry.accel as c_int
                );
            }
        }
    }
}

/// `T_Scroll`'s carry arm (`boom p_spec.c:2600-2618`).
///
/// Boom's `T_Scroll` carry arm (`boom p_spec.c:2596-2616`): walk the
/// affected sector's msecnode list and add the carry delta to every
/// eligible thing. The msecnode list includes things whose bounding box
/// merely overlaps the sector, which is the reference membership rule.
///
/// # Safety
///
/// The map arrays and the live sector msecnode lists must be valid.
unsafe fn carry_things(sec_index: c_int, dx: fixed_t, dy: fixed_t)
{
    let sec      = sectors.offset(sec_index as isize);
    let mut node = (*sec).touching_thinglist as *mut msecnode_t;

    while !node.is_null()
    {
        let mobj = (*node).m_thing;

        if !mobj.is_null() &&
            carry_eligible((*mobj).flags, (*mobj).z, (*sec).floorheight, i32::MIN)
            {
                (*mobj).momx = (*mobj).momx.wrapping_add(dx);
                (*mobj).momy = (*mobj).momy.wrapping_add(dy);
            }

        node = (*node).m_snext;
    }
}

/// `T_Scroll` (`boom p_spec.c:2544-2618`): control-sector displacement,
/// accelerative integration, then the kind-specific application.
///
/// Floor/ceiling texture offsets are spawned for order parity but not
/// applied (no runtime plane-offset fields; recorded visual gap).
///
/// # Safety
///
/// Called through the thinker dispatch only; the map must be live.
unsafe extern "C" fn t_scroll(s: *mut boom_scroll_t)
{
    let mut dx = (*s).dx;
    let mut dy = (*s).dy;

    if (*s).control != -1
    {
        let sec    = sectors.offset((*s).control as isize);
        let height = (*sec).floorheight + (*sec).ceilingheight;
        let delta  = height - (*s).last_height;

        (*s).last_height = height;
        dx =               FixedMul(dx, delta);
        dy =               FixedMul(dy, delta);
    }

    if (*s).accel != 0
    {
        (*s).vdx = (*s).vdx.wrapping_add(dx);
        (*s).vdy = (*s).vdy.wrapping_add(dy);
    }
    else
    {
        (*s).vdx = dx;
        (*s).vdy = dy;
    }

    if (*s).vdx == 0 && (*s).vdy == 0 { return; }

    match (*s).kind
    {
        KIND_SIDE =>
        {
            let side = sides.offset((*s).affectee as isize);
            (*side).textureoffset = (*side).textureoffset.wrapping_add((*s).vdx);
            (*side).rowoffset = (*side).rowoffset.wrapping_add((*s).vdy);
        }
        KIND_CARRY => carry_things((*s).affectee, (*s).vdx, (*s).vdy),
        // Floor/ceiling texture offsets are visual-only on this tree.
        _ => {}
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::info::{MF_NOCLIP, MF_NOGRAVITY};

    use crate::doom::p_tick::thinkercap;

    #[test]
    fn plan_decodes_the_boom_specials()
    {
        assert!(matches!(
            boom_scroller_plan(48, 160, -64, 0, 0),
            BoomScrollerPlan::None
        ));

        match boom_scroller_plan(250, 160, -64, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::Ceiling);
                assert_eq!((s.dx, s.dy), (-5, -2));
                assert!(!s.control && !s.accel);
            }
            _ => panic!("250 must decode to a ceiling scroller"),
        }

        match boom_scroller_plan(251, 160, -64, 0, 0)
        {
            BoomScrollerPlan::One(s) => assert_eq!(s.kind, BoomScrollKind::Floor),
            _ => panic!("251 must decode to a floor scroller"),
        }

        match boom_scroller_plan(252, 3200, 1600, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::Carry);
                assert_eq!((s.dx, s.dy), (9, 4));
            }
            _ => panic!("252 must decode to a carry scroller"),
        }

        match boom_scroller_plan(253, 3200, 1600, 0, 0)
        {
            BoomScrollerPlan::FloorAndCarry { floor, carry } =>
            {
                assert_eq!(floor.kind, BoomScrollKind::Floor);
                assert_eq!((floor.dx, floor.dy), (-100, 50));
                assert_eq!(carry.kind, BoomScrollKind::Carry);
                assert_eq!((carry.dx, carry.dy), (9, 4));
            }
            _ => panic!("253 must decode to floor + carry"),
        }

        match boom_scroller_plan(254, 160, -64, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::WallTag);
                assert_eq!((s.dx, s.dy), (5, -2));
            }
            _ => panic!("254 must decode to a tagged wall scroller"),
        }

        match boom_scroller_plan(255, 160, -64, 1234, -567)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::Side);
                assert_eq!((s.dx, s.dy), (-1234, -567));
            }
            _ => panic!("255 must decode to a sidedef scroller"),
        }
    }

    #[test]
    fn plan_decodes_control_and_accelerative_forms()
    {
        match boom_scroller_plan(245, 160, 0, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::Ceiling);
                assert!(s.control && !s.accel);
            }
            _ => panic!("245 must map to 250 with control"),
        }

        match boom_scroller_plan(214, 160, 0, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::Ceiling);
                assert!(s.control && s.accel);
            }
            _ => panic!("214 must map to 250 with control + accel"),
        }

        match boom_scroller_plan(249, 160, 0, 0, 0)
        {
            BoomScrollerPlan::One(s) =>
            {
                assert_eq!(s.kind, BoomScrollKind::WallTag);
                assert!(s.control && !s.accel);
            }
            _ => panic!("249 must map to 254 with control"),
        }
    }

    #[test]
    fn carry_eligible_follows_the_c_predicate()
    {
        assert!(carry_eligible(0, 0, 0, i32::MIN));
        assert!(!carry_eligible(0, 1, 0, i32::MIN));
        assert!(!carry_eligible(MF_NOGRAVITY, 1, 0, i32::MIN));
        assert!(carry_eligible(MF_NOGRAVITY, -1, 0, 0));
        assert!(!carry_eligible(MF_NOCLIP, 0, 0, 0));
    }

    #[test]
    fn spawn_emits_floor_then_carry_for_253()
    {
        use crate::doom::compat::complevel::{set_live_complevel, Complevel};
        use crate::doom::p_setup::{numsectors, numsides};
        use crate::doom::p_tick::P_InitThinkers;
        use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
        use crate::doom::z_zone::Z_Init;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            let old_sectors          = sectors;
            let old_numsectors       = numsectors;
            let old_lines            = lines;
            let old_numlines         = numlines;
            let old_sides            = sides;
            let old_numsides         = numsides;
            let mut sector: sector_t = std::mem::zeroed();

            sector.tag =           7;
            sector.floorheight =   0;
            sector.ceilingheight = 128 * FRACUNIT;

            let mut side: side_t = std::mem::zeroed();

            side.sector = &mut sector;

            let mut line: line_t = std::mem::zeroed();

            line.special =    253;
            line.tag =        7;
            line.dx =         3200;
            line.dy =         1600;
            line.sidenum[0] = 0;

            sectors =    &mut sector;
            numsectors = 1;
            sides =      &mut side;
            numsides =   1;
            lines =      &mut line;
            numlines =   1;

            set_live_complevel(Complevel::Boom);
            Z_Init();
            P_InitThinkers();
            spawn_boom_scrollers();

            let floor = thinkercap.next as *mut boom_scroll_t;

            assert_eq!((*floor).kind, KIND_FLOOR);
            assert_eq!(((*floor).dx, (*floor).dy), (-100, 50));
            assert_eq!((*floor).affectee, 0);

            let carry = (*floor).thinker.next as *mut boom_scroll_t;

            assert_eq!((*carry).kind, KIND_CARRY);
            assert_eq!(((*carry).dx, (*carry).dy), (9, 4));
            assert_eq!((*carry).affectee, 0);

            P_InitThinkers();
            sectors =    old_sectors;
            numsectors = old_numsectors;
            lines =      old_lines;
            numlines =   old_numlines;
            sides =      old_sides;
            numsides =   old_numsides;
        }

        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }
}
