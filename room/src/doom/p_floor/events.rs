//! Linedef-triggered floor events: `EV_DoFloor` (the per-type floor
//! spawner) and `EV_BuildStairs` (the staircase builder), whose
//! tag-scan and sector-walk orders are directly observable in the
//! simulation -- bit-exact with the event half of
//! `vendor/doomgeneric/p_floor.c`, including the two PRE-EXISTING
//! port divergences documented on `EV_DoFloor` (never normalize them
//! here).

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_int, c_void};

use crate::doom::m_fixed::FRACBITS;

use super::state::{
    floormove_t, FLOORSPEED, floor_lowerAndChange, floor_lowerFloor, floor_lowerFloorToLowest,
    floor_raiseFloor, floor_raiseFloor24, floor_raiseFloor24AndChange, floor_raiseFloor512,
    floor_raiseFloorCrush, floor_raiseFloorToNearest, floor_raiseFloorTurbo, floor_raiseToTexture,
    floor_turboLower, stair_build8, stair_turbo16,
};
use super::thinker::T_MoveFloor;
use crate::doom::c_ffi as cffi;
use crate::doom::c_ffi::LinedefFlag;
use crate::doom::m_fixed::{fixed_t, FRACUNIT};
use crate::doom::p_lights::{line_t, sector_t};
use crate::doom::p_setup::sectors;
use crate::doom::p_spec::{
    getSector, getSide, twoSided, P_FindHighestFloorSurrounding, P_FindLowestCeilingSurrounding,
    P_FindLowestFloorSurrounding, P_FindNextHighestFloor, P_FindSectorFromLineTag,
};
use crate::doom::p_tick::P_AddThinker;
use crate::doom::r_data::textureheight;
use crate::doom::z_zone::{Z_Malloc, PU_LEVSPEC};

/// Convenience alias for `c_int::MAX`, used as an initial "infinity" in texture height searches.
const INT_MAX: c_int = c_int::MAX;

/// Linedef-triggered event: activate floor movement on all tagged sectors.
///
/// For each sector whose tag matches `line`'s tag and that has no active
/// special, allocates a `floormove_t` thinker and configures it according to
/// `floortype`. Returns `1` if at least one floor was started, `0` otherwise.
///
/// # Safety
///
/// `line` must be a valid non-null pointer for the current map; the global
/// `sectors` array must be initialised.
///
/// # FIXME
/// The `floor_raiseFloorCrush` arm only sets `crush = 1` and leaves direction,
/// sector, speed, and `floordestheight` uninitialised. In C, the switch falls
/// through into `raiseFloor`, which sets those fields. The Rust port handles
/// `raiseFloor` and `raiseFloorCrush` as separate arms; only the `raiseFloor`
/// arm sets direction/speed/dest, so `raiseFloorCrush` sectors never actually
/// move. This is a behavioural divergence from the C original.
///
/// # FIXME
/// In the `floor_raiseFloor24` arm, the line
/// `(*floor).floordestheight = (*floor).sector.offset_from(sec as *mut sector_t) as fixed_t`
/// is a leftover dead assignment that is immediately overwritten. It is harmless
/// (the correct value is set on the next line) but should be removed.
#[no_mangle]
pub unsafe extern "C" fn EV_DoFloor(line: *mut line_t, floortype: c_int) -> c_int
{
    let mut secnum: c_int = -1;
    let mut rtn: c_int = 0;

    while
    {
        secnum = P_FindSectorFromLineTag(line as *mut cffi::line_t, secnum);
        secnum
    } >= 0
    {
        let sec = sectors.add(secnum as usize);

        if !(*sec).specialdata.is_null() { continue; }

        rtn = 1;
        let floor = Z_Malloc(
            std::mem::size_of::<floormove_t>() as c_int,
            PU_LEVSPEC,
            std::ptr::null_mut(),
        ) as *mut floormove_t;
        P_AddThinker(&mut (*floor).thinker);
        (*sec).specialdata = floor as *mut c_void;
        (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
            unsafe extern "C" fn(*mut floormove_t),
            unsafe extern "C" fn(*mut c_void),
        >(T_MoveFloor));
        (*floor).r#type = floortype;
        (*floor).crush = 0;

        match floortype
        {
            floor_lowerFloor =>
            {
                (*floor).direction = -1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = P_FindHighestFloorSurrounding(sec);
            }
            floor_lowerFloorToLowest =>
            {
                (*floor).direction = -1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = P_FindLowestFloorSurrounding(sec);
            }
            floor_turboLower =>
            {
                (*floor).direction = -1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED * 4;
                (*floor).floordestheight = P_FindHighestFloorSurrounding(sec);
                if(*floor).floordestheight != (*sec).floorheight { (*floor).floordestheight += 8 * FRACUNIT; }
            }
            //* `raiseFloorCrush` falls through into `raiseFloor` in the C
            //* switch (`p_floor.c` EV_DoFloor: `case raiseFloorCrush:
            //* floor->crush = true;` then straight into `case raiseFloor`),
            //* so the arm must configure direction/speed/dest too -- the
            //* crush flavour additionally sets the crush flag and lands 8
            //* units lower via the shared `floordestheight` adjustment
            //* below. Splitting the arms leaves the thinker with the
            //* Z_Malloc-zeroed `direction = 0` (an inert floor) and
            //* desyncs demos (caught by the Plutonia ps06-128 differential
            //* at tic 330: the tag-6 crusher never moved).
            floor_raiseFloorCrush | floor_raiseFloor =>
            {
                if floortype == floor_raiseFloorCrush { (*floor).crush = 1; }
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = P_FindLowestCeilingSurrounding(sec);
                if(*floor).floordestheight > (*sec).ceilingheight { (*floor).floordestheight = (*sec).ceilingheight; }
                (*floor).floordestheight -= (8 * FRACUNIT) * ((floortype == floor_raiseFloorCrush) as c_int);
            }
            floor_raiseFloorTurbo =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED * 4;
                (*floor).floordestheight = P_FindNextHighestFloor(sec, (*sec).floorheight);
            }
            floor_raiseFloorToNearest =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = P_FindNextHighestFloor(sec, (*sec).floorheight);
            }
            floor_raiseFloor24 =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                // FIXME: the next line is a dead assignment (offset_from produces the wrong type
                // and the value is immediately overwritten); it should be removed.
                (*floor).floordestheight = (*floor).sector.offset_from(sec as *mut sector_t) as fixed_t;
                (*floor).floordestheight = (*sec).floorheight + 24 * FRACUNIT;
            }
            floor_raiseFloor512 =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = (*sec).floorheight + 512 * FRACUNIT;
            }
            floor_raiseFloor24AndChange =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = (*sec).floorheight + 24 * FRACUNIT;
                (*sec).floorpic = (*(*line).frontsector).floorpic;
                (*sec).special = (*(*line).frontsector).special;
            }
            floor_raiseToTexture =>
            {
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                // jff 3/13/98 (boom p_floor.c:555-604): the Boom tier
                // initializes minsize at 32000<<FRACBITS (overflow-safe),
                // skips texture 0 (a placeholder, not a real texture), and
                // clamps the integral destination at 32000. Vanilla: the
                // MAXINT start, texture 0 counted, the raw sum.
                let boom = crate::doom::compat::queries::height_inits();
                let mut minsize: c_int = if boom { 32000 << FRACBITS } else { INT_MAX };
                for i in 0..(*sec).linecount as usize
                {
                    if twoSided(secnum, i as c_int) != 0
                    {
                        for side_idx in 0..2
                        {
                            let side = getSide(secnum, i as c_int, side_idx);
                            // Vanilla counts texture 0 (`>= 0`, the jff
                            // 8/14/98 complaint); Boom scans real textures
                            // only (`> 0`).
                            if if boom { (*side).bottomtexture > 0 } else { (*side).bottomtexture >= 0 }
                            {
                                let th = *textureheight.offset((*side).bottomtexture as isize);
                                if th < minsize { minsize = th; }
                            }
                        }
                    }
                }
                if boom
                {
                    let mut destheight = ((*sec).floorheight >> FRACBITS) + (minsize >> FRACBITS);
                    if destheight > 32000 { destheight = 32000; }
                    (*floor).floordestheight = destheight << FRACBITS;
                }
                else
                {
                    (*floor).floordestheight = (*sec).floorheight + minsize;
                }
            }
            floor_lowerAndChange =>
            {
                (*floor).direction = -1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = FLOORSPEED;
                (*floor).floordestheight = P_FindLowestFloorSurrounding(sec);
                (*floor).texture = (*sec).floorpic;

                for i in 0..(*sec).linecount as c_int
                {
                    if twoSided(secnum, i) != 0
                    {
                        let side0 = getSide(secnum, i, 0);
                        if (*side0).sector.offset_from(sectors) as c_int == secnum
                        {
                            let check_sec = getSector(secnum, i, 1);
                            if (*check_sec).floorheight == (*floor).floordestheight
                            {
                                (*floor).texture = (*check_sec).floorpic;
                                (*floor).newspecial = (*check_sec).special as c_int;
                                break;
                            }
                        }
                        else
                        {
                            let check_sec = getSector(secnum, i, 0);
                            if (*check_sec).floorheight == (*floor).floordestheight
                            {
                                (*floor).texture = (*check_sec).floorpic;
                                (*floor).newspecial = (*check_sec).special as c_int;
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    rtn
}

/// Linedef-triggered event: build a rising staircase starting from tagged sectors.
///
/// For each tagged sector, raises its floor by `stairsize` (8 or 16 units
/// depending on `stype`), then walks adjacent sectors that share the same floor
/// texture, raising each step by another `stairsize`. Sectors already moving are
/// skipped but the height counter still increments so the step sequence is
/// preserved.
///
/// Returns `1` if at least one stair was started, `0` otherwise.
///
/// # Safety
///
/// `line` must be a valid non-null pointer for the current map; the global
/// `sectors` array must be initialised.
#[no_mangle]
pub unsafe extern "C" fn EV_BuildStairs(line: *mut line_t, stype: c_int) -> c_int
{
    let mut secnum: c_int = -1;
    let mut rtn: c_int = 0;

    while
    {
        secnum = P_FindSectorFromLineTag(line as *mut cffi::line_t, secnum);
        secnum
    } >= 0
    {
        let mut sec = sectors.add(secnum as usize);

        if !(*sec).specialdata.is_null() { continue; }

        // The outer cursor's own value at this stair's start -- dsda's
        // separate index keeps this all along (`p_floor.c:849`, the
        // FIND_SECTORS entry value), while this tree shares one `secnum`
        // between the outer search and the inner walk. Pure local: no
        // sim effect below the restore arm.
        let start_secnum: c_int = secnum;

        rtn = 1;
        let mut floor = Z_Malloc(
            std::mem::size_of::<floormove_t>() as c_int,
            PU_LEVSPEC,
            std::ptr::null_mut(),
        ) as *mut floormove_t;
        P_AddThinker(&mut (*floor).thinker);
        (*sec).specialdata = floor as *mut c_void;
        (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
            unsafe extern "C" fn(*mut floormove_t),
            unsafe extern "C" fn(*mut c_void),
        >(T_MoveFloor));
        (*floor).direction = 1;
        (*floor).sector = sec as *mut sector_t;

        let (speed, stairsize): (fixed_t, fixed_t) = match stype
        {
            stair_build8 => (FLOORSPEED / 4, 8 * FRACUNIT),
            stair_turbo16 => (FLOORSPEED * 4, 16 * FRACUNIT),
            _ => (FLOORSPEED, 8 * FRACUNIT),
        };

        (*floor).speed = speed;
        let mut height: fixed_t = (*sec).floorheight + stairsize;
        (*floor).floordestheight = height;
        // jff 2/27/98: fix the uninitialized crush field. Boom gates this
        // on `demo_compatibility` (boom p_floor.c:739-745) -- byte-
        // INDEPENDENT, unlike the stepsize order below (`compatibility`,
        // :782-790); vanilla leaves `crush` untouched at this tier.
        if crate::doom::compat::queries::stair_crush_init()
        {
            (*floor).crush = if stype == stair_turbo16 { 1 } else { 0 };
        }

        let texture = (*sec).floorpic;

        // Find next sector to raise
        loop
        {
            let mut ok: c_int = 0;
            for i in 0..(*sec).linecount as c_int
            {
                let l = *(*sec).lines.offset(i as isize) as *mut line_t;
                if(*l).flags & LinedefFlag::TWOSIDED as i16 == 0 { continue; }

                let mut tsec = (*l).frontsector;
                let newsecnum = tsec.offset_from(sectors as *mut sector_t) as c_int;

                if secnum != newsecnum { continue; }

                tsec = (*l).backsector;
                let newsecnum = tsec.offset_from(sectors as *mut sector_t) as c_int;

                if(*tsec).floorpic != texture { continue; }

                // jff 6/19/98 (boom p_floor.c:782-790): the step height
                // increments BEFORE the busy check at vanilla, but only for
                // steps that actually start at Boom (the increment moved
                // after the check).
                if crate::doom::compat::queries::stairs()
                {
                    if !(*tsec).specialdata.is_null() { continue; }
                    height += stairsize;
                }
                else
                {
                    height += stairsize;
                    if !(*tsec).specialdata.is_null() { continue; }
                }

                sec = tsec as *mut cffi::sector_t;
                // ! The tip tracking used to be discarded here (`let
                // _secnum_new = newsecnum;`): the walked sector number
                // never reached the cursor, so the do-while's
                // `secnum != newsecnum` guard stopped matching after the
                // first step and every multi-step chain died at step
                // one. Restored vanilla cursor semantics
                // (vendor/doomgeneric/p_floor.c EV_BuildStairs :528,
                // `secnum = newsecnum;`) -- all-tier base correctness,
                // no compat gate.
                secnum = newsecnum;
                floor = Z_Malloc(
                    std::mem::size_of::<floormove_t>() as c_int,
                    PU_LEVSPEC,
                    std::ptr::null_mut(),
                ) as *mut floormove_t;

                P_AddThinker(&mut (*floor).thinker);

                (*sec).specialdata = floor as *mut c_void;
                (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
                    unsafe extern "C" fn(*mut floormove_t),
                    unsafe extern "C" fn(*mut c_void),
                >(T_MoveFloor));
                (*floor).direction = 1;
                (*floor).sector = sec as *mut sector_t;
                (*floor).speed = speed;
                (*floor).floordestheight = height;
                // jff 2/27/98 (boom p_floor.c:807): the stair's crush
                // field follows the stair type. Same byte-INDEPENDENT
                // `demo_compatibility` gate as the first step (:739-745);
                // the `compatibility` byte governs only the stepsize
                // order above.
                if crate::doom::compat::queries::stair_crush_init()
                {
                    (*floor).crush = if stype == stair_turbo16 { 1 } else { 0 };
                }
                ok = 1;
                break;
            }
            if ok == 0 { break; }
        }

        // mbf21 (dsda `p_floor.c:933-958`): the outer tag-search cursor
        // is comp-gated there, and the two sides split around the cursor
        // shape this tree walks. With the bit CLEAR -- the mbf21 DEFAULT
        // row (dsda `default_latest_options` seeds `.comp_stairs = 0`,
        // `dsda/options.c:134`, and `dsda_MBFOptions` selects that row
        // for every mbf-family level above mbf, `:305-315`) -- dsda
        // leaves its untouched cursor at the builder's own entry --
        // Boom's fixed resume (`boom p_floor.c:803` `secnum = osecnum`,
        // which MBF 2.03 keeps for the cleared byte,
        // `mbf p_floor.c:805-808`) -- so this arm IS the default-row
        // path at the tier: it winds the shared cursor back to the
        // start sector so the next `P_FindSectorFromLineTag` scans from
        // just past it. With the bit SET (an explicit override of the
        // default-0 byte) dsda re-positions its sector list to resume
        // ABOVE the stair tip (:949-957) -- the vanilla trash the inner
        // walk already leaves this cursor in (the T7b
        // `secnum = newsecnum` restore), so the set side is the
        // reference shape at this tier by construction and needs no
        // arm. Below mbf21 the arm is dead and the tiers keep
        // their landed bytes: vanilla trashes forever (the doomgeneric
        // anchor), and the MBF/Boom restore shapes (plus the
        // :940-948 buggy-emulation corner, whose `mbf <= level <
        // prboom_3` range selects this tree's Mbf tier) are those
        // tiers' own ledgered business (T8a audit row 3).
        if crate::doom::compat::queries::mbf21_stair_outer_restore()
        {
            secnum = start_secnum;
        }
    }
    rtn
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};
    use crate::doom::p_setup::numsectors;
    use crate::doom::p_tick::P_InitThinkers;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use crate::doom::z_zone::Z_Init;

    /// One-time engine boot for the stair drives: the Zone (`EV_BuildStairs`
    /// `Z_Malloc`s its thinkers) and the thinker-list cap. `Z_Init` grabs
    /// the platform zone once per process; the test binary never calls it
    /// elsewhere.
    fn boot_engine_once()
    {
        static BOOT: std::sync::Once = std::sync::Once::new();
        BOOT.call_once(|| unsafe
        {
            Z_Init();
            P_InitThinkers();
        });
    }

    /// Synthetic stair chain: `s0` (tag 7, the trigger) lines onto the
    /// BUSY `s1` and the free `s2`. All floors share `floorpic` 0 so the
    /// texture walk never stops. The busy middle sector is exactly the
    /// shape that separates the two upstream gates: the stepsize order
    /// (`compatibility`, boom p_floor.c:782-790) decides whether the
    /// skipped step still increments the running height (the vanilla
    /// double-step), while the crush inits (`demo_compatibility`,
    /// :739-745/:807) are byte-INDEPENDENT.
    struct StairFixture
    {
        sec_storage: Vec<cffi::sector_t>,
        line_storage: Vec<cffi::line_t>,
        line_ptrs: Vec<*mut c_void>,
    }

    impl StairFixture
    {
        /// `build8` steps 8 units, `turbo16` 16. `s0` starts at 64 units.
        unsafe fn new(stairsize: fixed_t) -> Self
        {
            let mut sec_storage: Vec<cffi::sector_t> =
                (0..3).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_storage: Vec<cffi::line_t> =
                (0..2).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_ptrs: Vec<*mut c_void> = Vec::with_capacity(2);

            let s0 = &mut sec_storage[0] as *mut cffi::sector_t;
            let s1 = &mut sec_storage[1] as *mut cffi::sector_t;
            let s2 = &mut sec_storage[2] as *mut cffi::sector_t;

            (*s0).tag = 7;
            (*s0).floorheight = 64 * FRACUNIT;
            (*s1).floorheight = 40 * FRACUNIT;
            (*s2).floorheight = 16 * FRACUNIT;
            // `s1` is already moving: the busy check must skip it.
            (*s1).specialdata = std::ptr::NonNull::<u8>::dangling().as_ptr() as *mut c_void;

            for (i, back) in [s1, s2].into_iter().enumerate()
            {
                let l = &mut line_storage[i] as *mut cffi::line_t;
                (*l).flags = LinedefFlag::TWOSIDED as i16;
                if i == 0 { (*l).tag = 7; } // the trigger line tags s0
                (*l).frontsector = s0 as *mut _;
                (*l).backsector = back as *mut _;
                line_ptrs.push(l as *mut c_void);
            }
            (*s0).linecount = 2;
            (*s0).lines = line_ptrs.as_mut_ptr();

            let _ = stairsize;
            StairFixture { sec_storage, line_storage, line_ptrs }
        }

        /// Linear `len`-sector stair chain: `s0` (tag 7, the trigger)
        /// carries one two-sided line onto `s1`, `s1` one onto `s2`, ...
        /// every link's front sector is the walked-from sector, all
        /// floors share `floorpic` 0, nobody is busy. This is the shape
        /// that separates a tip-tracking walk from a dead-after-step-one
        /// one: each walked-to sector carries its own outgoing line, so
        /// the do-while only keeps walking while the `secnum` cursor
        /// advances with the tip (vanilla p_floor.c:528).
        unsafe fn chain(len: usize) -> Self
        {
            assert!(len >= 2, "a chain needs a trigger and at least one tip");
            let mut sec_storage: Vec<cffi::sector_t> =
                (0..len).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_storage: Vec<cffi::line_t> =
                (0..len - 1).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_ptrs: Vec<*mut c_void> = Vec::with_capacity(len - 1);

            let base = sec_storage.as_mut_ptr();
            (*base).tag = 7;
            (*base).floorheight = 64 * FRACUNIT;
            // Distinct per-sector floors so a thinker landing on the
            // wrong sector cannot masquerade as the right one.
            for i in 1..len
            {
                (*base.add(i)).floorheight = (16 * i as fixed_t) * FRACUNIT;
            }
            for i in 0..len - 1
            {
                let l = &mut line_storage[i] as *mut cffi::line_t;
                (*l).flags = LinedefFlag::TWOSIDED as i16;
                if i == 0 { (*l).tag = 7; } // the trigger line tags s0
                (*l).frontsector = base.add(i) as *mut c_void;
                (*l).backsector = base.add(i + 1) as *mut c_void;
                line_ptrs.push(l as *mut c_void);
                (*base.add(i)).linecount = 1;
                (*base.add(i)).lines = line_ptrs.as_mut_ptr().add(i);
            }
            StairFixture { sec_storage, line_storage, line_ptrs }
        }

        /// The T7c3 outer-cursor discriminator: a walked chain whose tip
        /// is UNTAGGED, flanked by standalone tag-7 sectors BELOW the
        /// tip (`sB`, number 1) and ABOVE it (`sHi`, number 3). The
        /// chain builds `s0` (number 0, the trigger) -> `sTip`
        /// (number 2) and trashes the cursor to the tip, so the cursor
        /// shapes split on who gets their own stair afterwards:
        /// resume-above-tip (vanilla trash == dsda's mbf21 comp-SET
        /// "correct" re-position, `p_floor.c:949-957`) builds `sHi` and
        /// skips `sB`; resume-from-start (dsda's comp-CLEAR untouched
        /// cursor) builds `sB` then `sHi`; dsda's MBF-range buggy arm
        /// (`:940-948`, `mbf <= level < prboom_3` = this tree's Mbf
        /// tier) re-positions by the tip's LIST POSITION and kills the
        /// search on an untagged tip -- neither gets one.
        unsafe fn split_tagged() -> Self
        {
            let mut sec_storage: Vec<cffi::sector_t> =
                (0..4).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_storage: Vec<cffi::line_t> =
                (0..1).map(|_| unsafe { std::mem::zeroed() }).collect();
            let mut line_ptrs: Vec<*mut c_void> = Vec::with_capacity(1);

            let base = sec_storage.as_mut_ptr();
            (*base).tag = 7; // s0: the trigger
            (*base).floorheight = 64 * FRACUNIT;
            (*base.add(1)).tag = 7; // sB: standalone, below the tip
            (*base.add(1)).floorheight = 16 * FRACUNIT;
            (*base.add(2)).floorheight = 8 * FRACUNIT; // sTip: untagged chain tip
            (*base.add(3)).tag = 7; // sHi: standalone, above the tip
            (*base.add(3)).floorheight = 4 * FRACUNIT;

            let l = line_storage.as_mut_ptr();
            (*l).flags = LinedefFlag::TWOSIDED as i16;
            (*l).tag = 7; // the trigger line tags s0
            (*l).frontsector = base as *mut _;
            (*l).backsector = base.add(2) as *mut _;
            line_ptrs.push(l as *mut c_void);
            (*base).linecount = 1;
            (*base).lines = line_ptrs.as_mut_ptr();

            StairFixture { sec_storage, line_storage, line_ptrs }
        }

        unsafe fn install(&mut self) -> (*mut cffi::sector_t, c_int)
        {
            assert_eq!(self.line_storage.len(), self.line_ptrs.len(), "fixture wiring");
            let sectors_before = std::ptr::addr_of!(sectors).read();
            let numsectors_before = std::ptr::addr_of!(numsectors).read();
            sectors = self.sec_storage.as_mut_ptr();
            numsectors = self.sec_storage.len() as c_int;
            (sectors_before, numsectors_before)
        }

        unsafe fn restore(before: (*mut cffi::sector_t, c_int))
        {
            sectors = before.0;
            numsectors = before.1;
        }

        /// The `floormove_t` EV_BuildStairs joined for `sec_storage[i]`.
        unsafe fn thinker(&self, i: usize) -> *mut floormove_t
        {
            self.sec_storage[i].specialdata as *mut floormove_t
        }
    }

    /// Site test for the M2 fix: the stair `crush` inits are
    /// byte-INDEPENDENT (boom p_floor.c:739-745, 807 -- upstream's
    /// `demo_compatibility`, false for every Boom-format demo whatever
    /// the header byte, g_game.c:1993) while the stepsize order follows
    /// the byte (boom p_floor.c:782-790): at byte 0 the skipped busy
    /// step no longer increments the running height; vanilla and byte 1
    /// keep the double-step.
    #[test]
    fn boom_stairs_crush_init_is_byte_independent_and_stepsize_order_follows_the_byte()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();

        // (tier, byte-latched) x stype: the full three-state matrix.
        for (label, byte) in
            [("vanilla", None), ("boom-byte-0", Some(false)), ("boom-byte-1", Some(true))]
        {
            match byte
            {
                Some(false) =>
                {
                    set_live_complevel(Complevel::Boom);
                    latch_boom_demo_state(false, Default::default());
                }
                Some(true) =>
                {
                    set_live_complevel(Complevel::Boom);
                    latch_boom_demo_state(true, Default::default());
                }
                None =>
                {
                    set_live_complevel(Complevel::Vanilla);
                    clear_boom_demo_state();
                }
            }

            for (stype, stairsize, crush_at_boom) in
                [(stair_build8, 8 * FRACUNIT, 0), (stair_turbo16, 16 * FRACUNIT, 1)]
            {
                let mut fx = unsafe { StairFixture::new(stairsize) };
                let before = unsafe { fx.install() };

                let rtn = unsafe {
                    EV_BuildStairs(
                        fx.line_ptrs[0] as *mut cffi::line_t as *mut _,
                        stype,
                    )
                };
                assert_eq!(rtn, 1, "{label}: the stair starts");

                unsafe
                {
                    // First step: started on s0, dest one stairsize up.
                    let f0 = fx.thinker(0);
                    assert!(!f0.is_null(), "{label}: s0 thinker joined");
                    assert_eq!((*f0).floordestheight, 64 * FRACUNIT + stairsize);
                    // The crush init: byte-INDEPENDENT at the Boom tier
                    // (the M2 fix), untouched at vanilla -- which reads
                    // as 0 here only because our Z_Malloc zero-fills.
                    assert_eq!((*f0).crush, if byte.is_some() { crush_at_boom } else { 0 });

                    // Second step lands on the free s2. The stepsize
                    // order decides how much of the running height it
                    // carries: Boom byte 0 skips the busy s1 WITHOUT
                    // incrementing (dest = base + 2 steps); vanilla and
                    // Boom byte 1 increment across the skipped sector
                    // too (the vanilla double-step: base + 3 steps).
                    let f2 = fx.thinker(2);
                    assert!(!f2.is_null(), "{label}: s2 thinker joined");
                    let expected_steps = if byte == Some(false) { 2 } else { 3 };
                    assert_eq!((*f2).floordestheight, 64 * FRACUNIT + expected_steps * stairsize);
                    // The :807 site: same byte-independence as the first.
                    assert_eq!((*f2).crush, if byte.is_some() { crush_at_boom } else { 0 });

                    // The busy s1 keeps its own marker: no thinker was
                    // joined over it.
                    assert!(std::ptr::eq(
                        fx.sec_storage[1].specialdata,
                        std::ptr::NonNull::<u8>::dangling().as_ptr() as *mut c_void
                    ));
                }

                unsafe { StairFixture::restore(before); }
            }
        }

        // Restore the session defaults for the rest of the binary.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The T7b tip-tracking restore, through the real `EV_BuildStairs`
    /// walk: a 4-sector chain (s0 trigger -> s1 -> s2 -> s3) must build
    /// ALL steps with per-step heights. Discriminator: the pre-fix walk
    /// bound the walked sector number to a discarded local, so the
    /// do-while's `secnum != newsecnum` guard (vanilla p_floor.c:513)
    /// never matched past the first hop -- s2 and s3 got no thinker at
    /// all and their asserts fail on the pre-fix shape (the chain died
    /// after step one). All-tier base correctness, validated at the
    /// Vanilla tier: the cursor is not compat-gated anywhere.
    #[test]
    fn vanilla_stair_walk_tracks_the_tip_and_builds_every_step_of_the_chain()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();

        const SECTORS: usize = 4;
        let mut fx = unsafe { StairFixture::chain(SECTORS) };
        let before = unsafe { fx.install() };

        let rtn = unsafe
        {
            EV_BuildStairs(fx.line_ptrs[0] as *mut cffi::line_t as *mut _, stair_build8)
        };
        assert_eq!(rtn, 1, "the stair starts");

        unsafe
        {
            for i in 0..SECTORS
            {
                let f = fx.thinker(i);
                assert!(!f.is_null(), "s{i}: step {i} of the chain built");
                // Per-step heights: s0 dest = 64 + 8, each walked step
                // carries one more stairsize (the vanilla running
                // `height`, p_floor.c:494/:522).
                assert_eq!(
                    (*f).floordestheight,
                    (64 + 8 * (i as fixed_t + 1)) * FRACUNIT,
                    "s{i}: per-step floordestheight"
                );
                assert_eq!((*f).speed, FLOORSPEED / 4, "s{i}: build8 speed");
                assert_eq!((*f).direction, 1, "s{i}: raising");
            }
        }

        unsafe { StairFixture::restore(before); }

        // Restore the session defaults for the rest of the binary.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The mbf21 outer-cursor gate, through the real walk: comp_stairs
    /// SET (an explicit override; the default row carries 0,
    /// `dsda/options.c:134`) keeps the trash cursor -- the tagged sector
    /// below the tip is skipped and the one above it starts its own
    /// stair, exactly dsda's "correct" re-position and provably NOT the
    /// `:940-948` buggy shape (which would skip `sHi` too on an
    /// untagged tip). comp_stairs CLEAR (the default-row path) winds the
    /// cursor back to the
    /// builder's own start (dsda's untouched outer index), so `sB` gets
    /// its own stair. Below mbf21 the arm is dead by construction: the
    /// landed trash shape is byte-frozen (the ledger records the
    /// dsda-mbf deltas: comp-CLEAR restore, and the buggy arm's
    /// kill-on-untagged-tip).
    #[test]
    fn mbf21_stair_outer_cursor_is_dsda_exact()
    {
        use crate::doom::compat::demo::{latch_mbf_demo_state, MbfDemoState, MbfKnobs};

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();

        let mut fx = unsafe { StairFixture::split_tagged() };
        let before = unsafe { fx.install() };

        let mut run = | comp_stairs: u8, label: &str | unsafe
        {
            // Fresh specialdata per arm (the previous run's thinkers
            // would busy-block everything).
            for sec in fx.sec_storage.iter_mut() { sec.specialdata = std::ptr::null_mut(); }

            set_live_complevel(Complevel::Mbf21);
            latch_mbf_demo_state(MbfDemoState
            {
                knobs: MbfKnobs::default(),
                comp:
                {
                    let mut comp = [0u8; 32];
                    comp[16] = comp_stairs;
                    comp
                },
            });

            let rtn = EV_BuildStairs(
                fx.line_ptrs[0] as *mut cffi::line_t as *mut _,
                stair_build8,
            );
            assert_eq!(rtn, 1, "{label}: the stair starts");

            // The chain always builds both steps.
            let f0 = fx.thinker(0);
            assert!(!f0.is_null(), "{label}: s0 thinker joined");
            assert_eq!((*f0).floordestheight, 72 * FRACUNIT, "{label}: s0 dest");
            let ftip = fx.thinker(2);
            assert!(!ftip.is_null(), "{label}: the chain reached the tip");
            // The tip is a chain STEP: the running height carried one
            // increment past the trigger's 72 (the T7b walk semantics).
            assert_eq!((*ftip).floordestheight, 80 * FRACUNIT, "{label}: tip dest");

            (fx.thinker(1), fx.thinker(3))
        };

        // comp SET (an explicit override of the default-0 byte): resume
        // above the tip.
        let (fb, fhi) = run(1, "comp set");
        assert!(fb.is_null(), "comp set: the below-tip sector is skipped");
        assert!(!fhi.is_null(), "comp set: the above-tip sector starts its own stair");
        unsafe { assert_eq!((*fhi).floordestheight, 12 * FRACUNIT, "comp set: sHi dest"); }

        // comp CLEAR: dsda's untouched cursor resumes from the start
        // sector -- sB starts its own stair, then sHi follows.
        let (fb, fhi) = run(0, "comp clear");
        assert!(!fb.is_null(), "comp clear: the below-tip sector gets its own stair");
        unsafe { assert_eq!((*fb).floordestheight, 24 * FRACUNIT, "comp clear: sB dest"); }
        assert!(!fhi.is_null(), "comp clear: the above-tip sector starts its own stair");

        // The lower-tier freeze: whatever the (unlatched) comp state,
        // the landed trash cursor stands -- sB skipped, sHi built.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        unsafe
        {
            for sec in fx.sec_storage.iter_mut() { sec.specialdata = std::ptr::null_mut(); }

            let rtn = EV_BuildStairs(
                fx.line_ptrs[0] as *mut cffi::line_t as *mut _,
                stair_build8,
            );
            assert_eq!(rtn, 1, "vanilla: the stair starts");
            assert!(fx.thinker(1).is_null(), "vanilla: the below-tip sector stays skipped");
            assert!(!fx.thinker(3).is_null(), "vanilla: the above-tip sector still builds");
        }

        // The Mbf tier rides the same frozen shape (its own restore
        // shapes are the audit row's ledgered business).
        set_live_complevel(Complevel::Mbf);
        clear_boom_demo_state();
        unsafe
        {
            for sec in fx.sec_storage.iter_mut() { sec.specialdata = std::ptr::null_mut(); }

            let rtn = EV_BuildStairs(
                fx.line_ptrs[0] as *mut cffi::line_t as *mut _,
                stair_build8,
            );
            assert_eq!(rtn, 1, "mbf: the stair starts");
            assert!(fx.thinker(1).is_null(), "mbf: the below-tip sector stays skipped");
            assert!(!fx.thinker(3).is_null(), "mbf: the above-tip sector still builds");
        }

        // Restore the session defaults for the rest of the binary.
        unsafe { StairFixture::restore(before); }
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
