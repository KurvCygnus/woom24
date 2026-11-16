//! The movement/collision core: the teleport stomp, the blockmap
//! position check with its linedef/thing callbacks, `try_move` with the
//! bounded spechit drain, and the post-sector-move height clip --
//! bit-exact with the movement half of `vendor/doomgeneric/p_map.c`.
//! The guarded spechit store and the emulation trigger (catalog entry 1
//! / G1) live in `pit_check_line` here. Boom's Lost-Soul spawn
//! trajectory probe (`check_sides` / `pit_cross_line`, boom
//! p_map.c:264-276, 484-520) lives at the tail -- Boom-tier only.

// ! The file-private statics (`pe_x`/`pe_y`/`ls_x`/`ls_y`) keep their
// ! upstream C names verbatim: they are Boom-private data-tier surfaces,
// ! and data-tier renaming is deferred to freeze-zone retirement (the
// ! F10 naming ruling covers functions only) -- the case mismatch is
// ! contractual, not sloppiness.
#![allow(non_upper_case_globals)]

use crate::doom::c_ffi::{line_t, mobj_t, sector_t, subsector_t, LinedefFlag, MAPBLOCKSHIFT};
use crate::doom::compat::complevel::{live_complevel, Complevel};
use crate::doom::compat::queries::telefrag_bosses;
use crate::doom::g_game::gamemap;
use crate::doom::info::MobjInfo;
use crate::doom::m_bbox::BBox;
use crate::doom::m_fixed::{fixed_t, FixedDiv, FixedMul, FRACBITS, FRACUNIT};
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_inter::{P_DamageMobj, P_TouchSpecialThing};
use crate::doom::p_maputl::{
    lowfloor, openbottom, opentop, P_BlockLinesIterator, P_BlockThingsIterator, P_BoxOnLineSide,
    P_LineOpening, P_PointOnLineSide, P_SetThingPosition, P_UnsetThingPosition
};
use crate::doom::p_mobj::P_SetMobjState;
use crate::doom::p_mobj::consts::{MAXGEAR, MIF_FALLING, OVERDRIVE};
use crate::doom::p_setup::{bmaporgx, bmaporgy, lines};
use crate::doom::p_spec::P_CrossSpecialLine;
use crate::doom::r_main::{validcount, R_PointInSubsector};
use crate::doom::tables::{finesine, tantoangle, ANG90, ANGLETOFINESHIFT};
use std::ffi::{c_int, c_uint};
use std::ptr;
use super::consts::{
    MAXRADIUS, MAXSPECIALCROSS_ORIGINAL, MF_DROPOFF, MF_FLOAT, MF_MISSILE, MF_NOCLIP, MF_PICKUP,
    MF_SHOOTABLE, MF_SKULLFLY, MF_SOLID, MF_SPECIAL, MF_TELEPORT, MT_BRUISER, MT_KNIGHT, MT_PLAYER
};
use super::spechit::spechit_overrun;
use super::state::{
    blockline, ceilingline, felldown, floorline, floatok, numspechit, spechit, telefrag, tmbbox,
    tmceilingz, tmdropoffz, tmflags, tmfloorz, tmthing, tmunstuck, tmx, tmy, TeleptMobj
};
use super::state::deh_species_infighting;

/// The teleport stomp decision (`mbf p_map.c:212-214`, killough 8/9/98):
/// players always telefrag; with the comp[0] vanilla-restore byte set --
/// and everywhere below the Mbf tier, where the gate-C query is false --
/// the vanilla `gamemap == 30` arm stands, else the caller's `boss`
/// intent decides. Pure so the tier/comp select is drivable without map
/// geometry; `teleport_move` latches it into [`telefrag`] verbatim.
fn telefrag_latch(player_is_null: bool, boss: c_uint) -> c_int
{
    (!player_is_null || if telefrag_bosses() { boss != 0 } else { unsafe { gamemap == 30 } })
        as c_int
}

/// Blockmap iterator callback used by `teleport_move` to stomp any thing
/// occupying the teleport destination.
///
/// Returns 1 (true) to continue iteration in most cases; returns 0 (false)
/// only when the in-flight teleport is not allowed to stomp the thing,
/// aborting the teleport.
///
/// ## Technical Details
///
/// The 10000-damage stomp decision is demo-visible: the latch
/// (`mbf p_map.c:118-119` -- killough 8/9/98 made the gate the single
/// `telefrag` latch "consistent across all levels") decides which things
/// get stomped, and the damage lands in the demo state hash via health
/// and thing removal. Vanilla's inline `!player && gamemap != 30` abort
/// is the same predicate: at that tier the latch reduces to the
/// conjunction byte-identically.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockThingsIterator` by `teleport_move`
/// (retained via the `PIT_StompThing` export pin); never call it
/// directly. `thing` must be a valid, non-null pointer to an initialised
/// `mobj_t`; `tmthing` / `tmx` / `tmy` must have been set by the caller
/// before invocation.
///
/// # Safety
///
/// Raw `mobj_t` dereferences throughout; see On Calling.
#[doc(alias = "PIT_StompThing")]
#[export_name = "PIT_StompThing"]
pub unsafe extern "C" fn pit_stomp_thing(thing: *mut mobj_t) -> c_uint
{
    let thing = &*thing;

    if thing.flags & MF_SHOOTABLE == 0 { return 1; }

    let blockdist = thing.radius + (*tmthing).radius;

    if (thing.x - tmx).wrapping_abs() >= blockdist || (thing.y - tmy).wrapping_abs() >= blockdist { return 1; }

    if std::ptr::eq(thing, tmthing) { return 1; }

    // killough 8/9/98 (mbf p_map.c:118-119): the whole decision is the
    // `telefrag` latch now; vanilla's inline `!player && gamemap != 30`
    // shape is what the latch evaluates to below the Mbf tier.
    if telefrag == 0 { return 0; }

    P_DamageMobj(
        thing as *const _ as *mut TeleptMobj,
        tmthing as *mut TeleptMobj,
        tmthing as *mut TeleptMobj,
        10000
    );
    1
}

/// Teleport a thing to `(x, y)`, stomping any occupant at the destination.
///
/// Unlike `try_move`, this function does not check line-of-sight,
/// step height, or dropoff constraints — it is intended for teleporter
/// effects and spawn placement. `boss` is the caller's stomp intent
/// (`mbf p_map.c:206` -- `A_SpawnFly` passes true, `EV_Teleport` false);
/// at the Mbf tier with the demo's comp[0] byte clear it decides whether
/// monsters stomp. Returns 1 on success, 0 if the occupant may not be
/// stomped.
///
/// ## Technical Details
///
/// The re-link order (unset position, assign floorz/ceilingz/x/y, set
/// position) and the `numspechit = 0` reset are statement-order
/// load-bearing: the reset interacts with the spechit crossed-line
/// protocol, and the sector/blockmap relink order is what a demo's
/// subsequent collision queries observe.
///
/// ## On Calling
///
/// `thing` must be a valid, non-null pointer to a live `mobj_t` that is
/// already linked into the map (sector list and blockmap); blockmap and
/// sector structures must be fully initialised. Raw fixed-point
/// coordinates in; single-threaded sim only.
///
/// # Safety
///
/// Raw `mobj_t` and map-structure dereferences throughout; see On Calling.
#[doc(alias = "P_TeleportMove")]
#[export_name = "P_TeleportMove"]
pub unsafe extern "C" fn teleport_move(
    thing: *mut mobj_t,
    x: fixed_t,
    y: fixed_t,
    boss: c_uint
) -> c_uint
{
    // killough 8/9/98 (mbf p_map.c:212-214): latch the stomp decision
    // before touching anything -- see `telefrag_latch` for the select.
    telefrag = telefrag_latch((*thing).player.is_null(), boss);
    tmthing =  thing;
    tmflags =  (*thing).flags;
    tmx =      x;
    tmy =      y;

    // ! The bbox adds wrap like the reference's gcc build (extreme
    // ! coordinates overflow at i32 and the walk continues; WAD-driven
    // ! input must not panic). Both P_CheckPosition and P_TryMove share
    // ! this shape.
    tmbbox[BBox::TOP] =    y.wrapping_add((*tmthing).radius);
    tmbbox[BBox::BOTTOM] = y.wrapping_sub((*tmthing).radius);
    tmbbox[BBox::RIGHT] =  x.wrapping_add((*tmthing).radius);
    tmbbox[BBox::LEFT] =   x.wrapping_sub((*tmthing).radius);

    let newsubsec = R_PointInSubsector(x, y) as *mut subsector_t;

    ceilingline = ptr::null_mut();

    let sec = (*newsubsec).sector as *mut sector_t;

    tmfloorz =   (*sec).floorheight;
    tmdropoffz = tmfloorz;
    tmceilingz = (*sec).ceilingheight;

    validcount = validcount.wrapping_add(1);
    numspechit = 0;

    let xl = (tmbbox[BBox::LEFT] - bmaporgx - MAXRADIUS) >> MAPBLOCKSHIFT;
    let xh = (tmbbox[BBox::RIGHT] - bmaporgx + MAXRADIUS) >> MAPBLOCKSHIFT;
    let yl = (tmbbox[BBox::BOTTOM] - bmaporgy - MAXRADIUS) >> MAPBLOCKSHIFT;
    let yh = (tmbbox[BBox::TOP] - bmaporgy + MAXRADIUS) >> MAPBLOCKSHIFT;

    for bx in xl..=xh { for by in yl..=yh { if P_BlockThingsIterator(bx, by, Some(pit_stomp_thing)) == 0 { return 0; } } }

    P_UnsetThingPosition(thing);
    (*thing).floorz =   tmfloorz;
    (*thing).ceilingz = tmceilingz;
    // killough 11/98 (mbf p_map.c:262): the teleport destination's
    // dropoff floor rides the same write (side-car mirror; a no-op
    // below the MBF tier).
    crate::doom::p_enemy::friends::mbf_set_dropoffz(thing as *mut crate::doom::p_telept::mobj_t, tmdropoffz);
    (*thing).x = x;
    (*thing).y = y;
    P_SetThingPosition(thing);

    1
}

/// Blockmap linedef iterator callback for `check_position`.
///
/// Tests whether linedef `ld` blocks the current move. If the line is
/// two-sided and passable, `tmfloorz`, `tmceilingz`, and
/// `tmdropoffz` are updated to reflect the opening. Special linedefs
/// are recorded in `spechit` for later processing by `try_move`.
///
/// Returns 1 to continue iteration, 0 to abort (line blocks the move).
///
/// ## Technical Details
///
/// This is the catalog entry-1 / G1 site: the spechit push is
/// BOUNDS-GUARDED (mirrors woof/dsda-prboom2, where the spechit store is
/// always in-bounds and only the counting continues past the array) while
/// `numspechit` itself advances unbounded, and counts past
/// `MAXSPECIALCROSS_ORIGINAL` (8) trigger `spechit_overrun`'s emulated
/// writes. Vanilla doom2.exe trampled its own DOS `.bss` layout here;
/// that layout does not exist in this port, so an unguarded write would
/// clobber arbitrary wasm `.bss` neighbors instead (observed as the
/// browser ticdup=0 freeze). Demo compatibility for overrun demos is
/// preserved by the emulated writes. The bbox reject test and
/// `P_BoxOnLineSide` run BEFORE the push, so a trample can never affect
/// its own call -- only later lines in the same walk.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockLinesIterator` by `check_position`
/// (retained via the `PIT_CheckLine` export pin); never call it
/// directly. `ld` must be a valid, non-null pointer to an initialised
/// `line_t`; `tmthing`, `tmbbox`, `tmfloorz`, `tmceilingz`, and
/// `tmdropoffz` must have been initialised by `check_position`.
///
/// # Safety
///
/// Raw `line_t` / `mobj_t` and opening-global accesses throughout; see
/// On Calling.
/// killough 8/1/98 (`mbf p_map.c:307-318`): whether the moving thing is
/// NOT already intersecting `ld` at its current position -- the
/// no-movement overlap test the `tmunstuck` escapes require (only a
/// genuinely stuck thing may pass through a wall). The C shadows the
/// global `tmbbox` with a local scratch array; so does the port. The
/// bbox arms short-circuit in reference order.
///
/// # Safety
///
/// `tmthing` must be set by the position check in flight; `ld` must
/// point into the loaded lines array.
unsafe fn untouched(ld: *mut line_t) -> bool
{
    let ldr      = &*ld;
    let mut bbox = [0 as fixed_t; 4];
    let x        = (*tmthing).x;
    let y        = (*tmthing).y;

    bbox[BBox::RIGHT] = x + (*tmthing).radius;

    if bbox[BBox::RIGHT] <= ldr.bbox[BBox::LEFT] { return true; }

    bbox[BBox::LEFT] = x - (*tmthing).radius;

    if bbox[BBox::LEFT] >= ldr.bbox[BBox::RIGHT] { return true; }

    bbox[BBox::TOP] = y + (*tmthing).radius;

    if bbox[BBox::TOP] <= ldr.bbox[BBox::BOTTOM] { return true; }

    bbox[BBox::BOTTOM] = y - (*tmthing).radius;

    if bbox[BBox::BOTTOM] >= ldr.bbox[BBox::TOP] { return true; }

    P_BoxOnLineSide(bbox.as_mut_ptr(), ld) != -1
}

#[doc(alias = "PIT_CheckLine")]
#[export_name = "PIT_CheckLine"]
pub unsafe extern "C" fn pit_check_line(ld: *mut line_t) -> c_uint
{
    let ld = &*ld;

    if tmbbox[BBox::RIGHT] <=
        ld.bbox[BBox::LEFT] ||
        tmbbox[BBox::LEFT] >=
        ld.bbox[BBox::RIGHT] ||
        tmbbox[BBox::TOP] <=
        ld.bbox[BBox::BOTTOM] ||
        tmbbox[BBox::BOTTOM] >=
        ld.bbox[BBox::TOP] { return 1; }

    if P_BoxOnLineSide(
        std::ptr::addr_of_mut!(tmbbox[0]),
        ld as *const _ as *mut _
    ) !=
        -1 { return 1; }

    // killough 7/24/98 (mbf p_map.c:346-351): remember the blocking
    // one-sided line for the door-stuck classification -- then, at
    // demo version 203, let a wedged-in player escape ALONG the wall:
    // the cross product asks whether the destination pulls the thing
    // out in the line's direction. `tmunstuck` is always false below
    // Mbf, so the arm returns blocked exactly like the vanilla `return
    // 0` there.
    if ld.backsector.is_null()
    {
        blockline = ld as *const _ as *mut _;
        return (tmunstuck
            && !untouched(ld as *const _ as *mut _)
            && FixedMul(tmx - (*tmthing).x, ld.dy) > FixedMul(tmy - (*tmthing).y, ld.dx))
            as c_uint;
    }

    // killough 8/10/98 (dsda `p_map.c:631-634`): bouncing objects pass
    // through as missiles unless the line explicitly blocks projectiles
    // or everything; ML_JUMPOVER lines mark the rail pass-through (the
    // 32-unit bottom lift below) instead of the blocking ladder.
    let rail = (ld.flags as c_int) & 0x0080_0000 != 0;

    if ((*tmthing).flags & (crate::doom::info::MF_MISSILE | crate::doom::info::MF_BOUNCES)) ==
        0 ||
        (ld.flags as c_int) &
        0x0010_0000 !=
        0 ||
        (ld.flags as c_int) &
        0x8000 !=
        0
        {
            if !rail
            {
                //* mbf21 ML_BLOCKPLAYERS (F3-C C3-T6; dsda `p_map.c:607-611`): the
                //* 0x2000 flag joins the ML_BLOCKING disjunction for players --
                //* `(mbf21 && tmthing->player && ld->flags & ML_BLOCKPLAYERS)` --
                //* and the escape arm answers identically for both disjuncts
                //* (`return tmunstuck && !untouched(ld)`). Below the tier the
                //* disjunct is gated off (the vanilla/MBF blocking check stands
                //* byte-frozen; 0x2000 is inert data there).
                if (ld.flags as c_int) &
                    (LinedefFlag::BLOCKING as c_int) !=
                    0 ||
                    (crate::doom::compat::queries::mbf21_line_flags()
                && !(*tmthing).player.is_null()
                && (ld.flags as c_int) & (LinedefFlag::BLOCKPLAYERS as c_int) != 0)
                    {
                        // killough 8/1/98 (mbf p_map.c:355-357): the same escape
                        // arm for explicitly blocking lines.
                        return (tmunstuck && !untouched(ld as *const _ as *mut _)) as c_uint;
                    }

                // killough 8/9/98 (mbf p_map.c:358-361): monster-blockers don't
                // affect friends -- the reference gate is `!(MF_FRIEND ||
                // player)`, the vanilla one plain `!player`. F3-B item 4 (the
                // T4-machinery row the T5 report ledgered): below the Mbf tier
                // MF_FRIEND is never set (only the Mbf friend spawn paths set
                // it), so the conjunction reduces to the vanilla `!player` --
                // the goldens pin it. The friend read goes through
                // `compat::queries::is_friend`: dsda's 64-bit `flags` holds
                // MF_FRIEND at bit 34 and MF_TRANSLUCENT at bit 30, while this
                // port's i32 layout (mbf p_mobj.h:203) aliases the two -- an
                // exploded plasma ball (flags 0x40000010: NOBLOCKMAP +
                // TRANSLUCENT, the missile bit cleared by P_ExplodeMissile)
                // must still read as non-friendly here, or it passes
                // ML_BLOCKMONSTERS lines the reference blocks
                // (luall-1917 tic 28946).
                //
                //* mbf21 ML_BLOCKLANDMONSTERS (F3-C C3-T6; dsda `p_map.c:628-635`):
                //* the 0x1000 flag joins the monster-blocker disjunction for
                //* NON-FLOAT monsters -- `(mbf21 && ld->flags &
                //* ML_BLOCKLANDMONSTERS && !(tmthing->flags & MF_FLOAT))` -- under
                //* the same `!(MF_FRIEND || player)` wrapper (friends and players
                //* pass). Below the tier the disjunct is gated off (the reference's
                //* `ML_BLOCKFLOATERS` zdoom disjunct sits outside the compatible
                //* flag mask and has no port -- see the query doc).
                if (*tmthing).player.is_null() &&
                    !crate::doom::compat::queries::is_friend((*tmthing).flags) &&
                    ((ld.flags as c_int) & (LinedefFlag::BLOCKMONSTERS as c_int) != 0
                || (crate::doom::compat::queries::mbf21_line_flags()
                    && (ld.flags as c_int) & (LinedefFlag::BLOCKLANDMONSTERS as c_int) != 0
                    && (*tmthing).flags & crate::doom::info::MF_FLOAT == 0)) { return 0; }
            }
        }

    P_LineOpening(ld as *const _ as *mut _);

    // killough 8/10/98 (dsda `p_map.c:676-680`): the rail (ML_JUMPOVER)
    // line's bottom lifts by 32 when it sits exactly at the floor, so
    // monsters can step over the rail instead of being clipped by it.
    if rail && openbottom == tmfloorz { openbottom += 32 << FRACBITS; }

    if opentop < tmceilingz
    {
        tmceilingz =  opentop;
        ceilingline = ld as *const _ as *mut _;
        blockline =   ld as *const _ as *mut _;
    }

    if openbottom > tmfloorz
    {
        tmfloorz =  openbottom;
        floorline = ld as *const _ as *mut _;
        blockline = ld as *const _ as *mut _;
    }

    if lowfloor < tmdropoffz { tmdropoffz = lowfloor; }

    if ld.special != 0
    {
        //? Bounds-guarded push (mirrors woof/dsda-prboom2, where the spechit
        //? store is always in-bounds and only the counting continues past the
        //? array). Vanilla doom2.exe trampled its own DOS .bss layout here;
        //? that layout does not exist in this port, so an unguarded write
        //? would clobber arbitrary wasm .bss neighbors instead (observed as
        //? the browser ticdup=0 freeze). Demo compatibility for overrun
        //? demos is preserved by SpechitOverrun's emulated writes below.
        //? The store bound reads the compat::limits query (F2-M2); its
        //? Vanilla value is today's 20 slots, so the guard is unchanged.
        //? At the Boom tier the limit is removed by table doubling
        //? (boom p_map.c:341-347) and the overrun emulation is gated off
        //? with the same capability -- Boom never trampled.
        if crate::doom::compat::queries::enabled(
            crate::doom::compat::features::Feature::LimitRemoval
        ) { super::spechit::spechit_pool_store(numspechit as usize, ld as *const _ as *mut _); }
        else if numspechit >=
            0 &&
            (numspechit as usize) <
            crate::doom::compat::limits::max_specialcross() { spechit[numspechit as usize] = ld as *const _ as *mut _; }

        numspechit += 1;

        if numspechit >
            MAXSPECIALCROSS_ORIGINAL &&
            !crate::doom::compat::queries::enabled(
                crate::doom::compat::features::Feature::LimitRemoval
            ) { spechit_overrun(ld as *const _ as *mut _); }
    }

    1
}

/// Blockmap thing iterator callback for `check_position`.
///
/// Tests whether `thing` blocks or interacts with the moving object
/// (`tmthing`). Handles skull-fly collision damage, missile detonation,
/// same-species missile pass-through, and special item pickup. Returns 1
/// to continue blockmap iteration; returns 0 to stop (collision confirmed
/// or skull charge resolved).
///
/// ## Technical Details
///
/// The two `P_Random` draws (skull slam damage, missile damage) are
/// demo-synchronization surface: the draw COUNT and ORDER are pinned by
/// the F9 goldens (p_inter Deterministic-Aspects pattern) -- the
/// `(P_Random() % 8) + 1` pairs must stay at exactly these two arms in
/// exactly this order. The knight/bruiser species pass-through and the
/// `deh_species_infighting` gate decide missile blocking,
/// which is collision-visible per tic.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockThingsIterator` by `check_position`
/// (retained via the `PIT_CheckThing` export pin); never call it
/// directly. `thing` must be a valid, non-null pointer to an initialised
/// `mobj_t`; `tmthing`, `tmx`, `tmy`, and `tmflags` must have been set
/// by `check_position`.
///
/// # Safety
///
/// Raw `mobj_t` dereferences and RNG draws throughout; see On Calling.
#[doc(alias = "PIT_CheckThing")]
#[export_name = "PIT_CheckThing"]
pub unsafe extern "C" fn pit_check_thing(thing: *mut mobj_t) -> c_uint
{
    let thing = &*thing;

    if thing.flags & (MF_SOLID | MF_SPECIAL | MF_SHOOTABLE) == 0 { return 1; }

    let blockdist = thing.radius + (*tmthing).radius;

    if (thing.x - tmx).wrapping_abs() >= blockdist || (thing.y - tmy).wrapping_abs() >= blockdist { return 1; }

    if std::ptr::eq(thing, tmthing) { return 1; }

    // check for skulls slamming into things
    if (*tmthing).flags & MF_SKULLFLY != 0
    {
        let damage = ((P_Random_class(PrClass::SkullFly) % 8) + 1) * (*((*tmthing).info as *mut MobjInfo)).damage;

        P_DamageMobj(
            thing as *const _ as *mut TeleptMobj,
            tmthing as *mut TeleptMobj,
            tmthing as *mut TeleptMobj,
            damage
        );
        (*tmthing).flags &= !MF_SKULLFLY;
        (*tmthing).momx =   0;
        (*tmthing).momy =   0;
        (*tmthing).momz =   0;
        P_SetMobjState(
            tmthing as *mut TeleptMobj,
            (*((*tmthing).info as *mut MobjInfo)).spawnstate
        );
        return 0;
    }

    // missiles can hit other things
    if (*tmthing).flags & MF_MISSILE != 0
    {
        if (*tmthing).z > thing.z + thing.height { return 1; }

        if (*tmthing).z + (*tmthing).height < thing.z { return 1; }

        if !(*tmthing).target.is_null()
        {
            let target      = (*tmthing).target as *mut mobj_t;
            let target_type = (*target).type_;
            let thing_type  = thing.type_;

            // mbf21 (dsda `p_map.c:686-703` + `:1046-1055`): the
            // same-species immunity ladder generalizes to the
            // deh projectile-group columns (`P_ProjectileImmune`, the
            // SOURCE being the missile's TARGET -- the shooter): the
            // seeded rows reproduce the vanilla shape exactly
            // (PG_DEFAULT same-type for every species pair, the
            // PG_BARON pair for baron/knight), so a patch can extend
            // or dissolve each immunity independently. Below the tier
            // the type ladder stands byte-frozen (the recorded
            // gate-drift posture; dsda's arm is ungated).
            // The reference has ONE ladder here -- dsda's pit calls
            // `P_ProjectileImmune` in place of the vanilla species
            // compare with no fallback -- so at the tier the vanilla
            // type ladder does NOT run when the columns decline the
            // immunity (a GROUPLESS pair falls through to the damage
            // path). The shared `thing == target` skip and the
            // explode-without-damage arm are common to both ladders
            // (dsda `:1048-1054`: the `monsters_infight` knob lets deh
            // monsters slug each other with their own fire).
            let species_hit =
                if crate::doom::compat::queries::mbf21_projectile_groups()
                    { crate::doom::p_enemy::mbf21::projectile_immune(thing as *const _ as *mut TeleptMobj, target as *mut TeleptMobj) }
                else
                {
                    target_type ==
                        thing_type ||
                        (target_type == MT_KNIGHT && thing_type == MT_BRUISER) ||
                        (target_type == MT_BRUISER && thing_type == MT_KNIGHT)
                };

            if species_hit
            {
                if std::ptr::eq(thing, target) { return 1; }

                if thing_type != MT_PLAYER && deh_species_infighting == 0 { return 0; }
            }
        }

        if thing.flags & MF_SHOOTABLE == 0 { return (thing.flags & MF_SOLID == 0) as c_uint; }

        // mbf21 (dsda `p_map.c:1081-1105`): the ripper pass-through --
        // a missile whose per-thing `flags2` carries MF2_RIP rolls its
        // damage against `pr_mbf21` (#64), bleeds the victim (unless
        // MF_NOBLOOD), plays the type's deh `ripsound` column, damages,
        // resets the guarded spechit store and FLIES ON (`return true`
        // keeps the blockmap walk and the missile alive -- the
        // no-explode behavior). The reference's pushable-thrust tail
        // reads `MF2_PUSHABLE` / `MF2_CANNOTPUSH` -- heretic-family
        // extension bits no doom session can author (the mutator and
        // patch masks stop at the 19 mbf21 rows,
        // `d_deh.c:3467`/`:3472`) -- dead here, documented not ported.
        // Below the tier the vanilla damage-and-explode path is
        // byte-frozen (the recorded gate-drift posture).
        if crate::doom::compat::queries::mbf21_ripper_projectiles() &&
            (*(tmthing as *mut TeleptMobj)).flags2 &
            crate::doom::deh::mbf21::MF2_RIP !=
            0
            {
                // ! The info `damage` field is deh-authorable and
                // unbounded: the roll multiply wraps explicitly (gcc's
                // release wrap; WAD input must not panic a debug build).
                let damage   = ((P_Random_class(PrClass::Mbf21) & 3) + 2).
                    wrapping_mul((*((*tmthing).info as *mut MobjInfo)).damage);
                let thing_pt = thing as *const _ as *mut TeleptMobj;

                if thing.flags & crate::doom::info::MF_NOBLOOD == 0
                    { crate::doom::p_mobj::P_SpawnBlood((*tmthing).x, (*tmthing).y, (*tmthing).z, damage); }

                let rip = crate::doom::deh::mbf21::MOBJ_EXT[(*(tmthing as *mut TeleptMobj)).mobjtype as usize].
                    ripsound;

                if rip != crate::doom::sounds::Sfx::None
                    { crate::doom::s_sound::S_StartSound(tmthing as *mut std::ffi::c_void, rip as c_int); }

                P_DamageMobj(
                    thing_pt,
                    tmthing as *mut TeleptMobj,
                    (*tmthing).target as *mut TeleptMobj,
                    damage
                );
                numspechit = 0;
                return 1;
            }

        let damage = ((P_Random_class(PrClass::Damage) % 8) + 1) * (*((*tmthing).info as *mut MobjInfo)).damage;
        let target = (*tmthing).target as *mut TeleptMobj;

        P_DamageMobj(
            thing as *const _ as *mut TeleptMobj,
            tmthing as *mut TeleptMobj,
            target,
            damage
        );
        return 0;
    }

    // check for special pickup
    if thing.flags & MF_SPECIAL != 0
    {
        let solid = thing.flags & MF_SOLID;

        if tmflags & MF_PICKUP != 0 { P_TouchSpecialThing(thing as *const _ as *mut TeleptMobj, tmthing as *mut TeleptMobj); }

        return (solid == 0) as c_uint;
    }

    // killough 3/16/98 + 4/11/98: at Boom+ the tail is the two-clause
    // form (`boom p_map.c:468-469`, dsda `p_map.c:1182-1183`), so a
    // NON-solid mover (a corpse; death cleared MF_SOLID) passes through
    // solid obstacles and keeps momentum. Vanilla's
    // `demo_compatibility` short-circuit reduces it to the Chocolate
    // simple form (`p_map.c:384`), where a solid thing always blocks.
    // ! Why the clause order matters: the NOCLIP escape mirrors the
    // reference's `!(thing->flags & MF_NOCLIP)` inner negation.
    if crate::doom::compat::queries::boom_nonsolid_mover_pass_through()
        { (thing.flags & MF_SOLID == 0 || thing.flags & MF_NOCLIP != 0 || (*tmthing).flags & MF_SOLID == 0) as c_uint }
    else { (thing.flags & MF_SOLID == 0) as c_uint }
}

/// Test whether `thing` can occupy position `(x, y)` without clipping.
///
/// This is a pure query — it does not move the thing. As a side effect it
/// sets `tmfloorz`, `tmceilingz`, `tmdropoffz`, `spechit`, and
/// `numspechit` for the tested position. Things with `MF_PICKUP` may
/// pick up items encountered during the sweep.
///
/// Returns 1 if the position is unobstructed, 0 if blocked.
///
/// ## Technical Details
///
/// The scratchpad initialisation order (tmbbox, sector heights, then the
/// `validcount` bump) and the two-pass blockmap sweep (things first with
/// `MAXRADIUS` expansion, then lines without) are statement-order
/// load-bearing: callback outcomes feed back through the scratchpad
/// globals between iterations. The `validcount` bump is part of the
/// cross-module stamp protocol shared with p_sight / p_maputl. At the
/// Mbf21 tier a second, gated bump re-raises the counter between the
/// sweeps (dsda `p_map.c:1338-1343`) -- see the arm below.
///
/// ## On Calling
///
/// `thing` must be a valid, non-null pointer to an initialised `mobj_t`;
/// blockmap and all sector/linedef structures must be fully initialised.
/// Raw fixed-point coordinates in; `c_uint` 0/1 out; single-threaded sim
/// only.
///
/// # Safety
///
/// Raw `mobj_t` and map-structure dereferences throughout; see On Calling.
#[doc(alias = "P_CheckPosition")]
#[export_name = "P_CheckPosition"]
pub unsafe extern "C" fn check_position(thing: *mut mobj_t, x: fixed_t, y: fixed_t) -> c_uint
{
    tmthing = thing;
    tmflags = (*thing).flags;
    tmx =     x;
    tmy =     y;

    // ! The bbox adds wrap like the reference's gcc build (extreme
    // ! coordinates overflow at i32 and the walk continues; WAD-driven
    // ! input must not panic). Both P_CheckPosition and P_TryMove share
    // ! this shape.
    tmbbox[BBox::TOP] =    y.wrapping_add((*tmthing).radius);
    tmbbox[BBox::BOTTOM] = y.wrapping_sub((*tmthing).radius);
    tmbbox[BBox::RIGHT] =  x.wrapping_add((*tmthing).radius);
    tmbbox[BBox::LEFT] =   x.wrapping_sub((*tmthing).radius);

    let newsubsec = R_PointInSubsector(x, y) as *mut subsector_t;

    // killough 8/1/98 (mbf p_map.c:645): the sticky-escape records
    // reset with the ceiling line each probe.
    floorline =   ptr::null_mut();
    blockline =   ptr::null_mut();
    //* The `ceilingline` reset is load-bearing demo behavior at every
    //* complevel: vanilla doom2.exe left it stale across probes (a fresh
    //* `P_CheckPosition` never re-initialised it, so a missile's sky-wall
    //* test could read a line recorded by an unrelated earlier move), and
    //* every demo-compatible reference resets it per probe -- Chocolate
    //* `p_map.c:158` (and its second P_CheckPosition copy), Boom
    //* `p_map.c:420`, MBF `p_map.c:1285` (the combined
    //* `floorline = blockline = ceilingline = NULL`), dsda `p_map.c:3599`.
    //* Observable without the reset: a fireball blocked at a non-sky line
    //* must explode (the vanilla-shaped arm), but a stale sky-backed
    //* `ceilingline` makes the same arm vanish it -- the HR hrall-60542
    //* D2All demo diverges on exactly that at its first blocked fireball.
    ceilingline = ptr::null_mut();

    let sec = (*newsubsec).sector as *mut sector_t;

    tmfloorz =   (*sec).floorheight;
    tmdropoffz = tmfloorz;
    tmceilingz = (*sec).ceilingheight;

    // killough 8/1/98 (mbf p_map.c:647-650): whether object can get
    // out of a sticky situation -- only players (not voodoo dolls),
    // only at demo version 203 (the `mbf_engine_fixes()` gate). Always
    // false below Mbf, so the `tmunstuck &&` arms in `pit_check_line`
    // and `try_move_dropoff` reduce to the vanilla block there.
    tmunstuck = 
        !(*thing).player.is_null() &&
            ((*((*thing).player as *mut crate::doom::d_player::PlayerT)).mo as *mut mobj_t) ==
            thing &&
            crate::doom::compat::queries::mbf_engine_fixes();

    validcount = validcount.wrapping_add(1);
    numspechit = 0;

    if tmflags & MF_NOCLIP != 0 { return 1; }

    // ! The block-range arithmetic wraps like the reference's gcc build
    // ! (the wrapped bbox from extreme coordinates flows in here; WAD
    // ! input must not panic).
    let xl = tmbbox[BBox::LEFT].wrapping_sub(bmaporgx).wrapping_sub(MAXRADIUS) >> MAPBLOCKSHIFT;
    let xh = tmbbox[BBox::RIGHT].wrapping_sub(bmaporgx).wrapping_add(MAXRADIUS) >> MAPBLOCKSHIFT;
    let yl = tmbbox[BBox::BOTTOM].wrapping_sub(bmaporgy).wrapping_sub(MAXRADIUS) >> MAPBLOCKSHIFT;
    let yh = tmbbox[BBox::TOP].wrapping_sub(bmaporgy).wrapping_add(MAXRADIUS) >> MAPBLOCKSHIFT;

    for bx in xl..=xh { for by in yl..=yh { if P_BlockThingsIterator(bx, by, Some(pit_check_thing)) == 0 { return 0; } } }

    // ! Same wrap posture as the things block range above.
    let xl = tmbbox[BBox::LEFT].wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;
    let xh = tmbbox[BBox::RIGHT].wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;
    let yl = tmbbox[BBox::BOTTOM].wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;
    let yh = tmbbox[BBox::TOP].wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;

    // mbf21 (developer_spec.md:623-625; dsda `p_map.c:1338-1343`, at the
    // same spot: after the lines block-range computation, immediately
    // before the lines sweep): re-raise the traversal counter so a
    // nested line-stamping traversal reached from the things pass (the
    // RIP impact -> damage -> death -> spawn chains probing positions)
    // cannot make this sweep dedup-skip the lines it stamped -- dsda:
    // "Prevents edge cases where lines aren't checked when they should
    // be". Gated exactly like the reference's `if (mbf21)`: the single
    // top-of-function bump IS the lower tiers' byte-frozen stamp
    // protocol, and the extra increment is observable through the dedup
    // compare alone. (The spec-pinned 5ebd1c78 form was unconditional;
    // dsda later gated it, so ours matches HEAD with no deviation.)
    if crate::doom::compat::queries::mbf21_extra_validcount() { validcount = validcount.wrapping_add(1); }

    for bx in xl..=xh { for by in yl..=yh { if P_BlockLinesIterator(bx, by, Some(pit_check_line)) == 0 { return 0; } } }

    1
}

/// Attempt to move `thing` to `(x, y)`, triggering crossed linedef specials.
///
/// Calls `check_position` internally. If the position is valid and all
/// height constraints pass, the thing is re-linked at the new position and
/// any special linedefs in `spechit` that were actually crossed are
/// activated. Things with `MF_TELEPORT` or `MF_NOCLIP` skip special-line
/// processing.
///
/// Returns 1 on success, 0 if the move is blocked.
///
/// ## Technical Details
///
/// The height/dropoff gate ladder (`tmceilingz - tmfloorz < height`, the
/// 24-unit step and dropoff checks) and the re-link order are the
/// demo-visible decision surface. The spechit DRAIN at the end is
/// catalog entry 1's read side: entries beyond the array were never
/// stored (see the guarded push in `pit_check_line`), so the
/// decrement-then-skip loop never reads out of bounds, and
/// `P_CrossSpecialLine` fires in reverse crossing order exactly when the
/// drain's side-flip predicate says so.
///
/// ## On Calling
///
/// `thing` must be a valid, non-null pointer to a live `mobj_t` already
/// linked into the map; map data must be fully initialised. Raw
/// fixed-point coordinates in; `c_uint` 0/1 out; single-threaded sim only.
///
/// # Safety
///
/// Raw `mobj_t` / `line_t` dereferences throughout; see On Calling.
#[doc(alias = "P_TryMove")]
#[export_name = "P_TryMove"]
pub unsafe extern "C" fn try_move(thing: *mut mobj_t, x: fixed_t, y: fixed_t) -> c_uint { try_move_dropoff(thing, x, y, 0) }

/// killough's dropoff-parameterized `P_TryMove` (`mbf p_map.c:703`):
/// `dropoff` is 0 (no controlled dropoff), 1 (allowed) or 2 (the dog
/// ledge-jump: only up to a 128 drop and only when the target stands on
/// the other side). Below the MBF tier `controlled_dropoffs()` is false
/// and the body is the vanilla step exactly (the `dropoff` parameter is
/// dead); at the MBF tier the clipping block follows the reference's
/// comp/monkeys arms and records `felldown` for `P_Move`'s z-snap.
///
/// # Safety
///
/// `thing` must be a valid, non-null pointer to a live `mobj_t`; the
/// map structures must be initialised.
pub(crate) unsafe fn try_move_dropoff(
    thing: *mut mobj_t,
    x: fixed_t,
    y: fixed_t,
    dropoff: c_int
) -> c_uint
{
    floatok =  0;
    // killough 11/98 (mbf p_map.c:707): the dropoff flag resets with
    // floatok (read by P_Move's z-snap at the MBF tier; never set below
    // it).
    felldown = false;

    {
        let cp = check_position(thing, x, y);

        if cp == 0 { return 0; }
    }

    if (*thing).flags & MF_NOCLIP == 0
    {
        // killough 8/1/98 (mbf p_map.c:714-726): possibly allow escape
        // if otherwise stuck. The reference folds `floatok = true` into
        // the second disjunct (comma operator); the block mirrors that
        // exactly -- `floatok` stays clear when the first check fires.
        // `tmunstuck` is always false below Mbf, so the escape arm is
        // the vanilla unconditional block there.
        if tmceilingz -
            tmfloorz <
            (*thing).height ||
            {
                floatok = 1;
                (*thing).flags & MF_TELEPORT == 0 && tmceilingz - (*thing).z < (*thing).height
            } ||
            ((*thing).flags & MF_TELEPORT == 0 && tmfloorz - (*thing).z > 24 * FRACUNIT)
            {
                return (tmunstuck
                && (ceilingline.is_null() || !untouched(ceilingline))
                && (floorline.is_null() || !untouched(floorline))) as c_uint;
            }

        if (*thing).flags & (MF_DROPOFF | MF_FLOAT) == 0
        {
            //* comp_ledgeblock (F3-C C3-T6; dsda `p_map.c:1607-1608`):
            //* `dboolean ledgeblock = comp[comp_ledgeblock] && !(mbf21 &&
            //* thing->intflags & MIF_SCROLLING)` -- ledges block ground
            //* enemies at mbf21 (the comp byte defaults 1 there), and
            //* scroll/pusher/puller movement suppresses the clip for the
            //* NEXT xy move (dsda clears `MIF_SCROLLING` in the thinker
            //* right after each XY move, `p_mobj.c:1309`). The side-car
            //* intflags read is the MIF_FALLING precedent; on this tree no
            //* setter exists yet (the carry/pusher family is unported), so
            //* the disable arm is inert by construction -- carried for
            //* reference fidelity.
            let scrolling  =
                crate::doom::p_enemy::friends::mbf_intflags(
                    thing as *mut crate::doom::p_telept::mobj_t
                ) &
                    crate::doom::p_mobj::consts::MIF_SCROLLING !=
                    0;
            let ledgeblock = crate::doom::compat::queries::ledge_blocking() && !scrolling;

            if ledgeblock
            {
                // dsda's first branch with its leading disjunct true
                // (`p_map.c:1622-1631`: `(ledgeblock || !dropoff ||
                // <e6y prboom arm>) && tmfloorz - tmdropoffz > 24` -- the
                // third disjunct is dominated by `ledgeblock` here, so
                // the clip is dropoff-INDEPENDENT in this branch (a
                // dog's dropoff=2 jump fails too), and the branch has no
                // `else`: `felldown` stays false for a small step,
                // exactly like the reference. The disjunct's own tier
                // reach, for the comp branch below: LIVE at Mbf
                // (`mbf_compatibility <= prboom_2_compatibility` -- both
                // in the reference enum's range) and dead at mbf21
                // (`mbf21 > prboom_3 > prboom_2`).
                if tmfloorz - tmdropoffz > 24 * FRACUNIT { return 0; }
            }
            else if !crate::doom::compat::queries::controlled_dropoffs()
            {
                // Boom's P_TryMove clips only when `compatibility || !dropoff`
                // (boom p_map.c:655-660). P_XYMovement passes dropoff=true, so
                // with the compat byte 0 a >24 drop is allowed; the byte-1
                // vanilla-bug arm clips. Vanilla's 3-arg caller passes 0.
                // MBF/MBF21 keep the audited comp_dropoff arm unchanged.
                let clip =
                    if live_complevel() == Complevel::Boom { crate::doom::compat::demo::boom_bug_compat() || dropoff == 0 }
                    else { dropoff == 0 || !crate::doom::compat::queries::mbf21_comp_dropoff_permit() };

                if clip && tmfloorz - tmdropoffz > 24 * FRACUNIT { return 0; }
            }
            else
            {
                // killough 3/15/98, 7/24/98, 10/98, 11/98 (mbf p_map.c:740-753):
                // allow dropoffs in controlled circumstances; improve the
                // symmetry of the clipping on stairs when `monkeys` is set.
                if dropoff ==
                    0 ||
                    (dropoff == 2 // large jump down (e.g. dogs)
                        && (tmfloorz - tmdropoffz > 128 * FRACUNIT
                            || (*thing).target.is_null()
                            || (*(  (*thing).target as *mut crate::doom::p_telept::mobj_t)).z > tmdropoffz))
                    {
                        if !crate::doom::compat::queries::monkeys() { if tmfloorz - tmdropoffz > 24 * FRACUNIT { return 0; } }
                        else if (*thing).floorz -
                            tmfloorz >
                            24 * FRACUNIT ||
                            crate::doom::p_enemy::friends::mbf_dropoffz(thing as *mut crate::doom::p_telept::mobj_t) -
                            tmdropoffz >
                            24 * FRACUNIT { return 0; }
                    }
                else
                {
                    // dropoff allowed -- record whether it fell more than 24
                    // (read by P_Move's z-snap, mbf p_enemy.c:423).
                    felldown = (*thing).flags &
                        crate::doom::info::MF_NOGRAVITY ==
                        0 &&
                        (*thing).z -
                        tmfloorz >
                        24 * FRACUNIT;
                }
            }
        }

        //* killough 8/13/98 (dsda `p_map.c:1718-1723`): too big a step up
        //* for bouncers under gravity. `sentient` is the reference macro
        //* `p_mobj.h:439` (`health > 0 && info->seestate`). Inert on this
        //* tree until a `MF_BOUNCES` thing spawns (no bouncer body ships
        //* outside the DEH window), carried for ladder parity.
        if (*thing).flags &
            crate::doom::info::MF_BOUNCES !=
            0 &&
            (*thing).flags &
            (MF_MISSILE | crate::doom::info::MF_NOGRAVITY) ==
            0 &&
            !crate::doom::p_mobj::lifecycle::sentient(
                &*(thing as *mut crate::doom::p_telept::mobj_t)
            ) &&
            tmfloorz -
            (*thing).z >
            16 * FRACUNIT { return 0; }

        // killough 11/98 (dsda `p_map.c:1725-1728`): prevent falling
        // objects from going up too many steps. `intflags` rides the
        // side-car (the MIF_FALLING precedent at the torque engine);
        // `apply_torque` sets the bit for any moving thing, so the arm
        // bites whenever a faller probes an upward step.
        if crate::doom::p_enemy::friends::mbf_intflags(thing as *mut crate::doom::p_telept::mobj_t) &
            MIF_FALLING !=
            0 &&
            tmfloorz -
            (*thing).z >
            FixedMul((*thing).momx, (*thing).momx) + FixedMul((*thing).momy, (*thing).momy) { return 0; }
    }

    P_UnsetThingPosition(thing);

    let oldx = (*thing).x;
    let oldy = (*thing).y;

    (*thing).floorz =   tmfloorz;
    (*thing).ceilingz = tmceilingz;
    // killough 11/98 (mbf p_map.c:775): keep track of dropoffs (the
    // side-car mirror of `mobj->dropoffz`; a no-op below the MBF tier).
    crate::doom::p_enemy::friends::mbf_set_dropoffz(thing as *mut crate::doom::p_telept::mobj_t, tmdropoffz);
    (*thing).x = x;
    (*thing).y = y;
    P_SetThingPosition(thing);

    if (*thing).flags & (MF_TELEPORT | MF_NOCLIP) == 0
    {
        while numspechit > 0
        {
            numspechit -= 1;

            //? Entries beyond the table bound were never stored (at
            //? Vanilla see the guarded push in PIT_CheckLine; at Boom the
            //? table doubles, so the bound follows the live capacity and
            //? nothing is skipped).
            if numspechit as usize >= super::spechit::spechit_pool_bound() { continue; }

            let ld      = super::spechit::spechit_pool_load(numspechit as usize);
            let side    = P_PointOnLineSide((*thing).x, (*thing).y, ld);
            let oldside = P_PointOnLineSide(oldx, oldy, ld);

            if side != oldside && (*ld).special != 0
            {
                let linenum = ld.offset_from(lines);

                P_CrossSpecialLine(linenum as c_int, oldside, thing);
            }
        }
    }

    1
}

// ! killough 9/12/98 (mbf p_map.c:787-930): the ledge-torque engine --
// ! the consumption behind `things_fall_off_ledges()`. It reuses the
// ! movement-check `tmbbox`/`tmthing` scratch exactly like the reference
// ! (it runs from the thinker's at-rest arm, never nested inside a
// ! `P_CheckPosition` window, so no in-flight move can observe the
// ! overwrite). The `intflags`/`gear` state rides the friend side-car
// ! (`p_enemy/friends.rs`): the vanilla `mobj_t` layout pin has no room
// ! for them, and the vanilla path never reads them.

/// The `FixedDiv` slope-shift (`DBITS`, `mbf tables.h:69-70` --
/// `FRACBITS - SLOPEBITS`, SLOPEBITS 11). Bounds the `tantoangle` index:
/// `FixedDiv(y, x)` here is at most `FRACUNIT`, so the shift lands in
/// `0..=SLOPERANGE` by construction.
const DBITS: u32 = FRACBITS - 11;

/// Blockmap linedef callback for `apply_torque`: for every two-sided
/// pivot linedef the at-rest thing straddles, accumulate momentum away
/// from the side that floors below it -- killough's fake "torque" that
/// lets objects hanging off ledges fall (`mbf p_map.c:787-880`).
///
/// Returns 1 (true) unconditionally: torque never blocks iteration.
///
/// ## Technical Details
///
/// The lever arm is the raw integer cross product of the line direction
/// with `v1 -> center` (shift-truncated terms, NOT fixed-point). Its
/// sign selects the dropoff side, and the sector-floor conjunction then
/// demands the dropoff side to floor below the thing while the other
/// side supports it -- the "hanging more than halfway off" state. The
/// momentum magnitude is the lever arm times the slope sine (from
/// `tantoangle`/`finesine`), gear-scaled by `2^(OVERDRIVE - gear)`; the
/// overdrive loop halves an oversized impulse while stepping the gear
/// toward `MAXGEAR`. Multiple contacted linedefs are cumulative.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockLinesIterator` by [`apply_torque`]
/// (file-private: MBF keeps `PIT_ApplyTorque` static). `tmbbox` and
/// `tmthing` must have been set by `apply_torque`.
///
/// # Safety
///
/// `ld` must point into the loaded lines array; `tmthing` must be a
/// valid, non-null `mobj_t` linked into the map.
unsafe extern "C" fn pit_apply_torque(ld: *mut line_t) -> c_uint
{
    let ld = &*ld;

    if !ld.backsector.is_null() &&
        tmbbox[BBox::RIGHT] >
        ld.bbox[BBox::LEFT] &&
        tmbbox[BBox::LEFT] <
        ld.bbox[BBox::RIGHT] &&
        tmbbox[BBox::TOP] >
        ld.bbox[BBox::BOTTOM] &&
        tmbbox[BBox::BOTTOM] <
        ld.bbox[BBox::TOP] &&
        P_BoxOnLineSide(
            ptr::addr_of_mut!(tmbbox[0]),
            ld as *const _ as *mut _
        ) ==
        -1
        {
            let mo = &mut *tmthing;

            // Lever arm (`mbf p_map.c:805-809`): the raw cross product, in
            // shift-truncated integer units. C multiplies `int` terms; the
            // wrapping ops mirror that.
            let mut dist =
                (ld.dx >> FRACBITS).
                    wrapping_mul(mo.y >> FRACBITS).
                    wrapping_sub((ld.dy >> FRACBITS).wrapping_mul(mo.x >> FRACBITS)).
                    wrapping_sub((ld.dx >> FRACBITS).wrapping_mul((*ld.v1).y >> FRACBITS)).
                    wrapping_add((ld.dy >> FRACBITS).wrapping_mul((*ld.v1).x >> FRACBITS));
            let front    = (*(ld.frontsector as *mut sector_t)).floorheight;
            let back     = (*(ld.backsector as *mut sector_t)).floorheight;

            // Dropoff direction (`:812-817`): the thing's center of mass
            // must be above ground on one side while that side floors below
            // it -- i.e. it straddles the pivot over a drop.
            let dropoff_toward = if dist < 0 { front < mo.z && back >= mo.z }
                else { back < mo.z && front >= mo.z };

            if dropoff_toward
            {
                let mut x = ld.dx.wrapping_abs();
                let mut y = ld.dy.wrapping_abs();

                if y > x { std::mem::swap(&mut x, &mut y); }

                // Slope sine: the line's slope through tantoangle + 90
                // degrees back through finesine (`:845-846`).
                y = finesine[
                    ((tantoangle[(FixedDiv(y, x) >> DBITS) as usize] as u32)
                .wrapping_add(ANG90)
                >> ANGLETOFINESHIFT) as usize
                ];

                // Momentum is proportional to the lever arm, scaled by
                // 2^(OVERDRIVE - gear) (`:851-858`) -- the gear decays the
                // impulse as the thing keeps hanging, preventing
                // oscillation.
                let torque_ptr = tmthing as *mut crate::doom::p_telept::mobj_t;
                let mut gear   = crate::doom::p_enemy::friends::mbf_gear(torque_ptr);
                let scaled     = if gear < OVERDRIVE { y << (OVERDRIVE - gear) as u32 }
                    else { y >> (gear - OVERDRIVE) as u32 };

                dist = FixedDiv(FixedMul(dist, scaled), x);

                // Apply momentum away from the pivot linedef (`:863-864`).
                x = FixedMul(ld.dy, dist);
                y = FixedMul(ld.dx, dist);

                // Avoid moving too fast all of a sudden: step into
                // "overdrive" (`:868-871`).
                let mut mag = FixedMul(x, x).wrapping_add(FixedMul(y, y));

                while mag > FRACUNIT * 4 && gear < MAXGEAR
                {
                    gear += 1;
                    crate::doom::p_enemy::friends::mbf_set_gear(torque_ptr, gear);
                    x >>= 1;
                    y >>= 1;
                    mag >>= 1;
                }

                mo.momx = mo.momx.wrapping_sub(x);
                mo.momy = mo.momy.wrapping_add(y);
            }
        }

    1
}

/// Apply "torque" to an object hanging off a ledge: walk the thing's
/// contacted blockmap cells feeding [`pit_apply_torque`], then update
/// the falling mark and the gear from the resulting momentum (killough
/// 9/12/98, `mbf p_map.c:885-930`). The `things_fall_off_ledges`
/// consumption engine -- called from the thinker's at-rest arm
/// (`p_mobj/lifecycle.rs`) at the MBF tier.
///
/// ## Technical Details
///
/// The scratch reuse is the demo surface: `tmbbox`/`tmthing` carry the
/// thing's extents into the blockmap walk exactly like the reference,
/// `validcount` bumps under the shared stamp protocol so a line spanning
/// cells is torqued once, and the falling mark / gear ladder
/// (`MIF_FALLING`, `2^(OVERDRIVE - gear)` decay) ride the friend
/// side-car (no-op below the MBF tier where nothing is tracked).
///
/// ## On Calling
///
/// `mo` must be a valid, non-null `mobj_t` linked into the map, at rest
/// in the thinker's sense (`z == floorz`, no momentum). The blockmap
/// must be loaded.
///
/// # Safety
///
/// Raw `mobj_t`/`line_t` dereferences and the shared movement scratchpad
/// throughout; single-threaded sim only.
#[doc(alias = "P_ApplyTorque")]
#[export_name = "P_ApplyTorque"]
pub unsafe extern "C" fn apply_torque(mo: *mut mobj_t)
{
    tmbbox[BBox::LEFT] =   (*mo).x.wrapping_sub((*mo).radius);
    tmbbox[BBox::RIGHT] =  (*mo).x.wrapping_add((*mo).radius);
    tmbbox[BBox::BOTTOM] = (*mo).y.wrapping_sub((*mo).radius);
    tmbbox[BBox::TOP] =    (*mo).y.wrapping_add((*mo).radius);

    let xl         = (tmbbox[BBox::LEFT] - bmaporgx) >> MAPBLOCKSHIFT;
    let xh         = (tmbbox[BBox::RIGHT] - bmaporgx) >> MAPBLOCKSHIFT;
    let yl         = (tmbbox[BBox::BOTTOM] - bmaporgy) >> MAPBLOCKSHIFT;
    let yh         = (tmbbox[BBox::TOP] - bmaporgy) >> MAPBLOCKSHIFT;
    let torque_ptr = mo as *mut crate::doom::p_telept::mobj_t;
    let flags      = crate::doom::p_enemy::friends::mbf_intflags(torque_ptr); // remember the current state, for gear-change

    tmthing =    mo;
    validcount = validcount.wrapping_add(1); // prevents checking same line twice

    let mut bx = xl;

    while bx <= xh
    {
        let mut by = yl;

        while by <= yh
        {
            P_BlockLinesIterator(bx, by, Some(pit_apply_torque));
            by += 1;
        }

        bx += 1;
    }

    // If any momentum, mark object as 'falling' using engine-internal
    // flags (`:905-909`).
    let intflags = crate::doom::p_enemy::friends::mbf_intflags(torque_ptr);

    if (*mo).momx != 0 || (*mo).momy != 0 { crate::doom::p_enemy::friends::mbf_set_intflags(torque_ptr, intflags | MIF_FALLING); }
    else { crate::doom::p_enemy::friends::mbf_set_intflags(torque_ptr, intflags & !MIF_FALLING); }

    // If the object has been moving, step up the gear. This helps reach
    // equilibrium and avoid oscillations (`:915-921`).
    let intflags = crate::doom::p_enemy::friends::mbf_intflags(torque_ptr);

    if (intflags | flags) & MIF_FALLING == 0 { crate::doom::p_enemy::friends::mbf_set_gear(torque_ptr, 0); }
    else if crate::doom::p_enemy::friends::mbf_gear(torque_ptr) < MAXGEAR
        { crate::doom::p_enemy::friends::mbf_set_gear(torque_ptr, crate::doom::p_enemy::friends::mbf_gear(torque_ptr) + 1); }
}

/// Clip a thing's z-position after a nearby sector floor or ceiling has moved.
///
/// Re-runs `check_position` at the thing's current x/y to refresh
/// `tmfloorz` and `tmceilingz`, then adjusts `thing->z` if necessary.
/// Walking things rise and fall with the floor; floating things are only
/// pushed down if they would exceed the ceiling. Returns 0 if the thing no
/// longer fits in the vertical gap (caller should crush or block the move).
///
/// ## Technical Details
///
/// The crush-support predicate `ceilingz - floorz < height` is the
/// sector-crush decision fed back through `pit_change_sector`; the
/// onfloor sticky-z rule decides ride-along, which is movement-visible
/// the very next tic.
///
/// ## On Calling
///
/// `thing` must be a valid, non-null pointer to a live `mobj_t`; called
/// only from `pit_change_sector` during sector-height propagation.
/// Mutates the shared scratchpad via `check_position` -- not reentrant
/// with another position check in flight (single-threaded sim only).
///
/// # Safety
///
/// Raw `mobj_t` dereferences and scratchpad mutation; see On Calling.
#[doc(alias = "P_ThingHeightClip")]
#[export_name = "P_ThingHeightClip"]
pub unsafe extern "C" fn thing_height_clip(thing: *mut mobj_t) -> c_uint
{
    let onfloor = (*thing).z == (*thing).floorz;

    check_position(thing, (*thing).x, (*thing).y);
    (*thing).floorz =   tmfloorz;
    (*thing).ceilingz = tmceilingz;
    // killough 11/98 (mbf p_map.c:975): remember dropoffs -- the side-car
    // mirror of `mobj->dropoffz`; a no-op below the MBF tier. Without it a
    // thing riding a moving floor would torque against a stale ledge.
    crate::doom::p_enemy::friends::mbf_set_dropoffz(
        thing as *mut crate::doom::p_telept::mobj_t,
        tmdropoffz
    );

    if onfloor
    {
        (*thing).z = (*thing).floorz;

        // killough 11/98 (mbf p_map.c:980-982): possibly upset the balance
        // of objects hanging off ledges -- a max-gear faller that rides the
        // floor regains full torque strength (side-car mirror; the
        // untracked read is 0, so the arm is dead below the MBF tier).
        if crate::doom::p_enemy::friends::mbf_intflags(thing as *mut crate::doom::p_telept::mobj_t) &
            MIF_FALLING !=
            0 &&
            crate::doom::p_enemy::friends::mbf_gear(thing as *mut crate::doom::p_telept::mobj_t) >=
            MAXGEAR { crate::doom::p_enemy::friends::mbf_set_gear(thing as *mut crate::doom::p_telept::mobj_t, 0); }
    }
    else if (*thing).z + (*thing).height > (*thing).ceilingz { (*thing).z = (*thing).ceilingz - (*thing).height; }

    if (*thing).ceilingz - (*thing).floorz < (*thing).height { return 0; }

    1
}

//* Boom's Lost-Soul spawn trajectory probes (boom p_map.c:51-54, 264-276,
//* 484-520): Pain Elemental / Lost Soul positions plus the blocked-line
//* callback. Boom keeps these `static` (no C symbols); the port keeps them
//* file-private for the same reason. Reachable only through
//* `check_sides`, whose only caller is the Boom-tier skull spawn
//* (compat::queries::skull_wall()).

/// Pain Elemental x, set by `check_sides` (boom p_map.c:51).
static mut pe_x: fixed_t = 0;

/// Pain Elemental y, set by `check_sides` (boom p_map.c:52).
static mut pe_y: fixed_t = 0;

/// Lost Soul spawn-spot x, set by `check_sides` (boom p_map.c:53).
static mut ls_x: fixed_t = 0;

/// Lost Soul spawn-spot y, set by `check_sides` (boom p_map.c:54).
static mut ls_y: fixed_t = 0;

/// Blockmap line callback for `check_sides`: decides whether linedef `ld`
/// blocks the Pain Elemental -> Lost Soul trajectory (boom p_map.c:264-276).
/// One-sided/impassable lines whose bounding box overlaps `tmbbox` block
/// when the trajectory endpoints sit on opposite sides.
///
/// # Safety
///
/// `tmbbox` / `pe_x` / `pe_y` / `ls_x` / `ls_y` must be set by
/// `check_sides` before the iteration; `ld` must point into the loaded
/// lines array.
#[doc(alias = "PIT_CrossLine")]
unsafe extern "C" fn pit_cross_line(ld: *mut line_t) -> c_uint
{
    if ((*ld).flags as c_int & LinedefFlag::TWOSIDED as c_int == 0
        || (*ld).flags as c_int & LinedefFlag::BLOCKING as c_int != 0
        || (*ld).flags as c_int & LinedefFlag::BLOCKMONSTERS as c_int != 0) &&
        {
            let ld_bbox = (*ld).bbox;

            !(tmbbox[BBox::LEFT] > ld_bbox[BBox::RIGHT]
                || tmbbox[BBox::RIGHT] < ld_bbox[BBox::LEFT]
                || tmbbox[BBox::TOP] < ld_bbox[BBox::BOTTOM]
                || tmbbox[BBox::BOTTOM] > ld_bbox[BBox::TOP])
        } &&
        P_PointOnLineSide(pe_x, pe_y, ld) !=
        P_PointOnLineSide(ls_x, ls_y, ld)
        {
            return 0; // line blocks trajectory
        }

    1 // line doesn't block trajectory
}

/// Check whether the line from `actor` to `(x, y)` crosses a blocking
/// linedef (boom p_map.c:484-520 `Check_Sides`). Used by the Boom-tier
/// Lost Soul spawn to refuse spawns across one-sided, impassable, or
/// monster-blocking lines.
///
/// Returns 1 when the trajectory is blocked (the spawn must be refused),
/// 0 when clear.
///
/// ## Technical Details
///
/// `tmbbox` is repurposed as the trajectory bounding box for the
/// duration of the scan (Boom shares the global the same way); the
/// `validcount` bump is the same-lune-once guard shared with
/// `P_BlockLinesIterator`.
///
/// # Safety
///
/// Map globals must be loaded; `actor` must be a valid mobj.
#[doc(alias = "Check_Sides")]
pub unsafe fn check_sides(actor: *mut mobj_t, x: fixed_t, y: fixed_t) -> c_int
{
    pe_x = (*actor).x;
    pe_y = (*actor).y;
    ls_x = x;
    ls_y = y;

    // Here is the bounding box of the trajectory.
    tmbbox[BBox::LEFT] =   if pe_x < x { pe_x }
        else { x };
    tmbbox[BBox::RIGHT] =  if pe_x > x { pe_x }
        else { x };
    tmbbox[BBox::TOP] =    if pe_y > y { pe_y }
        else { y };
    tmbbox[BBox::BOTTOM] = if pe_y < y { pe_y }
        else { y };

    // Determine which blocks to look in for blocking lines.
    let xl = (tmbbox[BBox::LEFT] - bmaporgx) >> MAPBLOCKSHIFT;
    let xh = (tmbbox[BBox::RIGHT] - bmaporgx) >> MAPBLOCKSHIFT;
    let yl = (tmbbox[BBox::BOTTOM] - bmaporgy) >> MAPBLOCKSHIFT;
    let yh = (tmbbox[BBox::TOP] - bmaporgy) >> MAPBLOCKSHIFT;

    // Prevents checking same line twice.
    validcount += 1;

    for bx in xl..=xh
    {
        for by in yl..=yh
        {
            if P_BlockLinesIterator(bx, by, Some(pit_cross_line)) == 0
            {
                return 1; // blocked
            }
        }
    }

    0 // clear
}

#[cfg(test)]
mod tests
{
    use std::ffi::{c_int, c_uint};

    use crate::doom::c_ffi::{line_t, mobj_t, sector_t, vertex_t, LinedefFlag};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{
        clear_boom_demo_state, latch_boom_demo_state, latch_mbf_demo_state, MbfDemoState, MbfKnobs
    };

    use crate::doom::g_game::gamemap;

    use crate::doom::m_bbox::BBox;

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::super::state::{tmbbox, telefrag, tmthing, tmx, tmy};

    use super::{check_position, pit_check_line, pit_stomp_thing, telefrag_latch};

    /// The F3-B friend/blockmonsters exclusion (killough 8/9/98, `mbf
    /// p_map.c:358-361`): `PIT_CheckLine` blocks a `ML_BLOCKMONSTERS`
    /// line only for things that are neither players nor `MF_FRIEND`
    /// carriers. Drives `pit_check_line` with a two-sided
    /// `ML_BLOCKMONSTERS` line straddled by `tmbbox`: a plain monster is
    /// blocked (the vanilla answer, pinned at Vanilla too), an `MF_FRIEND`
    /// thing at the Mbf tier passes -- the T4-machinery row the T5 report
    /// ledgered. Below Mbf the bit is unreachable by construction (only
    /// the Mbf friend spawn paths set it), so the folded conjunction is
    /// byte-identical there; the goldens pin that half.
    #[test]
    fn mbf_friend_passes_blockmonsters_line()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            // Vertical two-sided ML_BLOCKMONSTERS line at x = 0 with an
            // open span (floor 0, ceiling 256*FRACUNIT both sides).
            let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
            let mut back: Box<sector_t>  = Box::new(std::mem::zeroed());
            let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

            v1.x =                0;
            v1.y =                -FRACUNIT;
            v2.x =                0;
            v2.y =                FRACUNIT;
            front.floorheight =   0;
            front.ceilingheight = 256 * FRACUNIT;
            back.floorheight =    0;
            back.ceilingheight =  256 * FRACUNIT;

            let ld = &mut *line;

            ld.v1 =          &mut *v1;
            ld.v2 =          &mut *v2;
            ld.dx =          0;
            ld.dy =          2 * FRACUNIT;
            ld.flags =       (LinedefFlag::TWOSIDED | LinedefFlag::BLOCKMONSTERS) as c_int as i16;
            ld.sidenum =     [0, 0];
            ld.bbox =        
                [
                    FRACUNIT,// TOP
                    -FRACUNIT,// BOTTOM
                    0,// LEFT
                    0// RIGHT
                ];
            ld.frontsector = &mut *front as *mut sector_t as *mut _;
            ld.backsector =  &mut *back as *mut sector_t as *mut _;

            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());

            mo.x =      0;
            mo.y =      0;
            mo.radius = 16 * FRACUNIT;
            mo.height = 56 * FRACUNIT;
            mo.flags =  2i64; // MF_SOLID

            let mut drive =
                |
                    flags: i64
                | -> c_int 
                {
                    mo.flags =             flags;
                    tmthing =              &mut *mo;
                    tmx =                  0;
                    tmy =                  0;
                    tmbbox[BBox::TOP] =    FRACUNIT;
                    tmbbox[BBox::BOTTOM] = -FRACUNIT;
                    tmbbox[BBox::LEFT] =   -FRACUNIT;
                    tmbbox[BBox::RIGHT] =  FRACUNIT;
                    pit_check_line(ld as *mut line_t) as c_int
                };

            // Vanilla: a plain monster is blocked (the unguarded arm).
            set_live_complevel(Complevel::Vanilla);
            assert_eq!(drive(0), 0, "vanilla blocks the plain monster");

            // Mbf: the plain monster is still blocked; the friend passes.
            set_live_complevel(Complevel::Mbf);
            assert_eq!(drive(0), 0, "mbf blocks the plain monster");
            assert_eq!(drive(crate::doom::info::MF_FRIEND), 1, "mbf friend passes the blocker");

            set_live_complevel(Complevel::Vanilla);
        }
    }

    /// The bit-30 alias regression (luall-1917 tic 28946): an exploded
    /// plasma ball carries `MF_NOBLOCKMAP | MF_TRANSLUCENT` (0x40000010)
    /// after `P_ExplodeMissile` clears the missile bit, and this port's
    /// i32 flag layout shares TRANSLUCENT's bit 30 with MF_FRIEND. The
    /// monster-blocker gate must read tier-gated (`compat::queries::
    /// is_friend`), or the exploded ball reads as a friend and sails
    /// through `ML_BLOCKMONSTERS` lines the reference blocks -- the
    /// reference's 64-bit flags keep FRIEND at bit 34 with TRANSLUCENT
    /// at bit 30, so its gate answers "not a friend" for the same word.
    /// Drives the same straddled ML_BLOCKMONSTERS fixture: the exploded
    /// ball is blocked at every tier below Mbf (and the raw FRIEND bit
    /// must NOT leak a pass at Boom either); at Mbf the bit is the real
    /// friend bit (covered by the sibling test above).
    #[test]
    fn exploded_translucent_missile_blocked_by_blockmonsters()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            // Same line shape as `mbf_friend_passes_blockmonsters_line`.
            let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
            let mut back: Box<sector_t>  = Box::new(std::mem::zeroed());
            let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

            v1.x =                0;
            v1.y =                -FRACUNIT;
            v2.x =                0;
            v2.y =                FRACUNIT;
            front.floorheight =   0;
            front.ceilingheight = 256 * FRACUNIT;
            back.floorheight =    0;
            back.ceilingheight =  256 * FRACUNIT;

            let ld = &mut *line;

            ld.v1 =          &mut *v1;
            ld.v2 =          &mut *v2;
            ld.dx =          0;
            ld.dy =          2 * FRACUNIT;
            ld.flags =       (LinedefFlag::TWOSIDED | LinedefFlag::BLOCKMONSTERS) as c_int as i16;
            ld.sidenum =     [0, 0];
            ld.bbox =        
                [
                    FRACUNIT,// TOP
                    -FRACUNIT,// BOTTOM
                    0,// LEFT
                    0// RIGHT
                ];
            ld.frontsector = &mut *front as *mut sector_t as *mut _;
            ld.backsector =  &mut *back as *mut sector_t as *mut _;

            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());

            mo.x =      0;
            mo.y =      0;
            mo.radius = 16 * FRACUNIT;

            const EXPLODED_PLASMA: i64 = crate::doom::info::MF_NOBLOCKMAP | crate::doom::compat::translucency::MF_TRANSLUCENT;
            let mut drive              =
                |
                    flags: i64
                | -> c_int 
                {
                    mo.flags =             flags;
                    tmthing =              &mut *mo;
                    tmx =                  0;
                    tmy =                  0;
                    tmbbox[BBox::TOP] =    FRACUNIT;
                    tmbbox[BBox::BOTTOM] = -FRACUNIT;
                    tmbbox[BBox::LEFT] =   -FRACUNIT;
                    tmbbox[BBox::RIGHT] =  FRACUNIT;
                    pit_check_line(ld as *mut line_t) as c_int
                };

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            assert_eq!(drive(EXPLODED_PLASMA), 0, "vanilla blocks the exploded ball");

            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            assert_eq!(drive(EXPLODED_PLASMA), 0, "boom blocks the exploded ball");
            // The 64-bit flags migration moved MF_FRIEND to bit 34 and
            // killed the i32 TRANSLUCENT alias, so the is_friend read is
            // the reference's raw bit test at EVERY tier (dsda
            // `p_map.c:628-635` has no layer gate either): a genuine
            // FRIEND bit passes the monster-blocker at Boom exactly as
            // at Mbf. The i32-era "the aliased bit must not leak"
            // expectation this assertion once pinned is dead data --
            // `queries::friend_and_translucent_bits_never_alias` is the
            // standing pin for the alias class.
            assert_eq!(
                drive(crate::doom::info::MF_FRIEND),
                1,
                "boom: a genuine FRIEND bit passes the blocker (raw read)"
            );

            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp: [0u8; 32] });
            // The 64-bit layout separates TRANSLUCENT (bit 30) from
            // MF_FRIEND (bit 34): the exploded ball carries no FRIEND
            // bit, so the raw is_friend read is false and the
            // monster-blocker blocks it -- the i32-era "bit 30 is the
            // friend bit" shape this assertion once pinned died with
            // the migration.
            assert_eq!(
                drive(EXPLODED_PLASMA),
                0,
                "mbf: TRANSLUCENT is not FRIEND (64-bit layout), ball is blocked"
            );

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// The mbf21 linedef flags (F3-C C3-T6; dsda `p_map.c:607-635`):
    /// `ML_BLOCKPLAYERS` (0x2000) joins the ML_BLOCKING disjunction for
    /// player things and `ML_BLOCKLANDMONSTERS` (0x1000) joins the
    /// monster-blocker disjunction for NON-FLOAT monsters (players and
    /// `MF_FRIEND` carriers pass both). Drives `pit_check_line` with a
    /// two-sided line carrying each flag over the same straddled bbox as
    /// the blockmonsters fixture. Below the tier both disjuncts are gated
    /// off -- the same flags are inert data on the frozen vanilla/MBF
    /// checks (the freeze pin drives the plain monster at Vanilla/Boom).
    #[test]
    fn mbf21_line_flags_block_players_and_land_monsters()
    {
        use crate::doom::d_player::PlayerT;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            // The shared line shape: vertical two-sided at x = 0 with an
            // open span, like the blockmonsters fixture. The backing boxes
            // travel WITH the line (a closure-local return would dangle).
            struct FlagLine
            {
                _v1: Box<vertex_t>,
                _v2: Box<vertex_t>,
                _front: Box<sector_t>,
                _back: Box<sector_t>,
                line: Box<line_t>
            }

            let build_line          =
                |
                    flags: c_int
                | -> FlagLine 
                {
                    let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
                    let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
                    let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
                    let mut back: Box<sector_t>  = Box::new(std::mem::zeroed());
                    let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

                    v1.x =                0;
                    v1.y =                -FRACUNIT;
                    v2.x =                0;
                    v2.y =                FRACUNIT;
                    front.floorheight =   0;
                    front.ceilingheight = 256 * FRACUNIT;
                    back.floorheight =    0;
                    back.ceilingheight =  256 * FRACUNIT;

                    let ld = &mut *line;

                    ld.v1 =          &mut *v1;
                    ld.v2 =          &mut *v2;
                    ld.dx =          0;
                    ld.dy =          2 * FRACUNIT;
                    ld.flags =       (flags | LinedefFlag::TWOSIDED as c_int) as i16;
                    ld.sidenum =     [0, 0];
                    ld.bbox =        
                        [
                            FRACUNIT,// TOP
                            -FRACUNIT,// BOTTOM
                            0,// LEFT
                            0// RIGHT
                        ];
                    ld.frontsector = &mut *front as *mut sector_t as *mut _;
                    ld.backsector =  &mut *back as *mut sector_t as *mut _;
                    FlagLine { _v1: v1, _v2: v2, _front: front, _back: back, line }
                };
            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());
            let pbox: Box<PlayerT>  = Box::new(std::mem::zeroed());
            let mut drive           =
                |
                    line: *mut line_t,
                    flags: i64,
                    with_player: bool
                | -> c_int 
                {
                    mo.flags =  flags;
                    mo.player = if with_player { pbox.as_ref() as *const PlayerT as *mut PlayerT as *mut _ }
                        else { std::ptr::null_mut() };

                    let ld = line;

                    tmthing =              Box::as_mut_ptr(&mut mo);
                    tmx =                  0;
                    tmy =                  0;
                    tmbbox[BBox::TOP] =    FRACUNIT;
                    tmbbox[BBox::BOTTOM] = -FRACUNIT;
                    tmbbox[BBox::LEFT] =   -FRACUNIT;
                    tmbbox[BBox::RIGHT] =  FRACUNIT;
                    pit_check_line(ld) as c_int
                };

            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            // ML_BLOCKLANDMONSTERS: the grounded monster is blocked; the
            // floater, the player and the friend pass.
            let mut land          = build_line(LinedefFlag::BLOCKLANDMONSTERS as c_int);
            let land: *mut line_t = &mut *land.line;

            assert_eq!(drive(land, 0, false), 0, "the land-monster line blocks a grounded monster");
            assert_eq!(
                drive(land, crate::doom::info::MF_FLOAT, false),
                1,
                "a floater passes the land-monster line"
            );
            assert_eq!(drive(land, 0, true), 1, "a player passes the land-monster line");
            assert_eq!(
                drive(land, crate::doom::info::MF_FRIEND, false),
                1,
                "a friend passes the land-monster line"
            );

            // ML_BLOCKPLAYERS: the player is blocked; the monster passes.
            let mut players_only          = build_line(LinedefFlag::BLOCKPLAYERS as c_int);
            let players_only: *mut line_t = &mut *players_only.line;

            assert_eq!(drive(players_only, 0, true), 0, "the player line blocks a player");
            assert_eq!(drive(players_only, 0, false), 1, "a monster passes the player line");

            // Freeze pins: below the tier both flags are inert data.
            set_live_complevel(Complevel::Vanilla);
            assert_eq!(drive(land, 0, false), 1, "vanilla: the land-monster line passes a monster");
            assert_eq!(drive(players_only, 0, true), 1, "vanilla: the player line passes a player");
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            assert_eq!(drive(land, 0, false), 1, "boom: the land-monster line passes a monster");
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// The F3-B telefrag-bosses consumption site (killough 8/9/98, `mbf
    /// p_map.c:97, 212-214`): `P_TeleportMove` latches the stomp decision
    /// into `telefrag` -- players always; with the demo's comp_telefrag
    /// byte clear at the Mbf tier the caller's `boss` intent decides,
    /// otherwise (and everywhere below Mbf) the vanilla `gamemap == 30`
    /// arm stands -- and `PIT_StompThing`'s whole gate becomes that
    /// single latch (`mbf p_map.c:118-119`). The pure matrix pins the
    /// select for every (tier, comp, boss, gamemap) arm, including the
    /// consistency change (a boss-less teleport no longer stomps on the
    /// boss map at the Mbf tier); the callback half drives
    /// `pit_stomp_thing` through the wired latch with a shootable
    /// occupant -- blocked (health untouched) where the vanilla arm
    /// stands, damaged (return 1) where the MBF arm does. The occupant
    /// rides 20000 health so the death state machine stays out of the
    /// fixture, and carries MF_NOCLIP so the knockback block (whose
    /// 10000-damage thrust multiply overflows in the debug profile) is
    /// skipped -- the only roll left is the pain roll, and every
    /// RNG-sensitive consumer in the suite self-seeds, so it is inert.
    #[test]
    fn telefrag_latch_and_stomp_follow_tier_and_comp()
    {
        let _g             = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let gamemap_before = unsafe { gamemap };
        let vanilla        =
            |
                boss: c_uint
            | -> c_int 
            {
                set_live_complevel(Complevel::Vanilla);
                clear_boom_demo_state();
                telefrag_latch(true, boss)
            };
        let mbf            =
            |
                comp_telefrag: u8,
                boss: c_uint
            | -> c_int 
            {
                set_live_complevel(Complevel::Mbf);

                let mut comp = [0u8; 32];

                comp[0] = comp_telefrag; // comp_telefrag
                latch_mbf_demo_state(
                    MbfDemoState
                    {
                        knobs: MbfKnobs::default(),
                        comp
                    }
                );
                telefrag_latch(true, boss)
            };

        // Players always telefrag, every tier.
        assert_eq!(telefrag_latch(false, 0), 1, "vanilla player telefrags");
        set_live_complevel(Complevel::Mbf);
        assert_eq!(telefrag_latch(false, 0), 1, "mbf player telefrags");

        // Vanilla arm below Mbf and at Mbf-with-comp: the boss map only;
        // the boss intent is ignored.
        unsafe 
        {
            gamemap = 1
        }

        ;
        assert_eq!(vanilla(1), 0, "vanilla monster cannot stomp off-map30");
        assert_eq!(mbf(1, 1), 0, "comp_telefrag = 1 ignores the boss intent");

        unsafe { gamemap = 30 }

        ;
        assert_eq!(vanilla(1), 1, "vanilla monster stomps on the boss map");
        assert_eq!(mbf(1, 1), 1, "comp_telefrag = 1 stomps on the boss map");

        // The MBF arm: the boss intent decides -- including the
        // consistency change, a boss-less teleport NOT stomping on the
        // boss map.
        assert_eq!(mbf(0, 1), 1, "mbf boss intent stomps");
        assert_eq!(mbf(0, 0), 0, "mbf boss-less teleport does not stomp on map30");

        // The callback half: wire the latch like `teleport_move` does,
        // then drive `pit_stomp_thing` with a shootable occupant. The
        // occupant carries MF_NOCLIP so the knockback block (whose
        // 10000-damage thrust multiply overflows in the debug profile)
        // is skipped -- the gate under test is the latch, not the
        // thrust.
        unsafe 
        {
            let mut mover: Box<mobj_t> = Box::new(std::mem::zeroed());

            mover.radius = 16 * FRACUNIT;

            let mut minfo: Box<crate::doom::info::MobjInfo> = Box::new(std::mem::zeroed());

            minfo.mass = 100;

            let mut target: Box<mobj_t> = Box::new(std::mem::zeroed());

            target.radius = 16 * FRACUNIT;
            target.info =   &mut *minfo as *mut crate::doom::info::MobjInfo as *mut _;

            let target_ptr: *mut mobj_t = &mut *target;
            let mover_ptr: *mut mobj_t  = &mut *mover;
            let drive                   =
                |
                    latched: c_int
                | -> c_int 
                {
                    telefrag =             latched;
                    (*target_ptr).flags =  crate::doom::info::MF_SHOOTABLE | crate::doom::info::MF_NOCLIP;
                    (*target_ptr).health = 20000;
                    tmthing =              mover_ptr;
                    tmx =                  0;
                    tmy =                  0;
                    (*target_ptr).x =      0;
                    (*target_ptr).y =      0;
                    pit_stomp_thing(target_ptr) as c_int
                };

            // Vanilla arm, off the boss map: the teleport aborts, the
            // occupant is untouched.
            gamemap = 1;
            assert_eq!(drive(vanilla(1)), 0, "vanilla blocks the monster teleport");
            assert_eq!(target.health, 20000, "blocked teleport leaves the occupant");

            // MBF arm with the boss intent: the 10000-damage stomp lands
            // (the occupant survives on 20000 health so the death state
            // machine stays out of the crafted fixture).
            set_live_complevel(Complevel::Mbf);
            assert_eq!(drive(mbf(0, 1)), 1, "mbf boss teleport stomps");
            assert_eq!(target.health, 10000, "the stomp dealt its 10000 damage");

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            gamemap = gamemap_before;
        }
    }

    /// The F3-B item 2 z half (killough 9/12/98, mbf `p_mobj.c:621-636`
    /// and `p_map.c:787-930`): the thinker's at-rest arm drives a
    /// non-sentient thing hanging over a ledge to the torque. The crafted
    /// map is one pivot linedef (vertical, pointing north) between a
    /// support floor 0 (back/west) and a pit floor -64 (front/east), one
    /// blockmap cell, and a corpse-class thing resting on the lip with
    /// its center just over the drop and `dropoffz` tracked to the pit
    /// floor. Outcomes: at the Mbf tier with comp_falloff clear the thing
    /// is armed, pushed 2 map units/tic away from the support toward the
    /// drop, and marked `MIF_FALLING`; vanilla and Boom take the vanilla
    /// shape byte-identically (no arm, no momentum); comp_falloff = 1
    /// restores it at Mbf. The drop-side selection is pinned from the
    /// other edge: the same thing with its center on the support side
    /// takes the arm (`MIF_ARMED`) but no push -- the reference's
    /// dropoff-direction conjunction -- leaving the torque state reset.
    #[test]
    fn falloff_torque_follows_tier_and_comp()
    {
        use std::ffi::c_short;

        use crate::doom::info::MobjInfo;
        use crate::doom::p_enemy::friends::{
            mbf_attach_mobj, mbf_detach_mobj, mbf_gear, mbf_init_thinkers, mbf_intflags,
            mbf_set_dropoffz
        };
        use crate::doom::p_mobj::consts::{MIF_ARMED, MIF_FALLING};
        use crate::doom::p_mobj::P_MobjThinker;
        use crate::doom::p_setup::{
            bmapheight, bmaporgx, bmaporgy, bmapwidth, blockmap, blockmaplump, lines
        };
        use crate::doom::p_telept::mobj_t;
        use crate::doom::r_main::validcount;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        mbf_init_thinkers();

        unsafe 
        {
            // The ledge geometry (fixed-point throughout).
            let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
            let mut back: Box<sector_t>  = Box::new(std::mem::zeroed());
            let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

            v1.x =                0;
            v1.y =                -128 * FRACUNIT;
            v2.x =                0;
            v2.y =                128 * FRACUNIT;
            front.floorheight =   -64 * FRACUNIT; // the pit (east, the line's front)
            front.ceilingheight = 256 * FRACUNIT;
            back.floorheight =    0; // the support platform (west)
            back.ceilingheight =  256 * FRACUNIT;

            let ld = &mut *line;

            ld.v1 =          &mut *v1;
            ld.v2 =          &mut *v2;
            ld.dx =          0;
            ld.dy =          256 * FRACUNIT;
            ld.slopetype =   1; // ST_VERTICAL
            ld.bbox =        
                [
                    128 * FRACUNIT,// TOP
                    -128 * FRACUNIT,// BOTTOM
                    0,// LEFT
                    0// RIGHT
                ];
            ld.frontsector = &mut *front as *mut sector_t as *mut _;
            ld.backsector =  &mut *back as *mut sector_t as *mut _;

            let mut lines_array: [line_t; 1] = [*ld];

            // One blockmap cell at (0, 0) listing linedef 0. The lump's
            // leading delimiter keeps both iterator flavors (the Mbf tier
            // skips it, vanilla reads it as linedef 0 and the validcount
            // dedupe collapses the double visit) on the same single visit.
            let mut lump: [c_int; 3]    = [0, 0, -1];
            let mut offsets: [c_int; 1] = [0];

            // Save/restore the engine statics the drive touches.
            let lines_before   = std::ptr::addr_of!(lines).
                read();
            let bm_before      = std::ptr::addr_of!(blockmap).
                read();
            let bml_before     = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before       = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before       = std::ptr::addr_of!(bmapheight).
                read();
            let orgx_before    = std::ptr::addr_of!(bmaporgx).
                read();
            let orgy_before    = std::ptr::addr_of!(bmaporgy).
                read();
            let vc_before      = std::ptr::addr_of!(validcount).
                read();
            let tmthing_before = std::ptr::addr_of!(tmthing).
                read();
            let tmbbox_before  = tmbbox;

            lines =        lines_array.as_mut_ptr();
            blockmap =     offsets.as_mut_ptr();
            blockmaplump = lump.as_mut_ptr();
            bmapwidth =    1;
            bmapheight =   1;
            bmaporgx =     0;
            bmaporgy =     0;

            // The hanger: corpse-class (health 0, no seestate -> not
            // sentient), at rest on the lip floor with its center 8 units
            // over the drop, radius overhanging the pit, and the tracked
            // `dropoffz` at the pit floor (the P_TryMove / height-clip
            // mirror state).
            let mut minfo: Box<MobjInfo> = Box::new(std::mem::zeroed());
            let mut mo: Box<mobj_t>      = Box::new(std::mem::zeroed());
            let mo_ptr: *mut mobj_t      = &mut *mo;

            (*mo_ptr).x =        8 * FRACUNIT;
            (*mo_ptr).y =        0;
            (*mo_ptr).z =        0;
            (*mo_ptr).floorz =   0;
            (*mo_ptr).ceilingz = 256 * FRACUNIT;
            (*mo_ptr).radius =   16 * FRACUNIT;
            (*mo_ptr).height =   56 * FRACUNIT;
            (*mo_ptr).health =   0;
            (*mo_ptr).flags =    0; // gravity applies, no count-kill, no skull
            (*mo_ptr).tics =     -1;
            (*mo_ptr).info =     &mut *minfo as *mut MobjInfo as *mut _;

            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState::default()); // all comp zero
            mbf_attach_mobj(mo_ptr); // seeds dropoffz = floorz = 0
            mbf_set_dropoffz(mo_ptr, -64 * FRACUNIT); // slid halfway off: the pit below

            let reset_at_rest =
                |
                    x: c_int
                | 
                {
                    (*mo_ptr).x =    x;
                    (*mo_ptr).momx = 0;
                    (*mo_ptr).momy = 0;
                    (*mo_ptr).momz = 0;
                    validcount += 1;
                };

            // Mbf, comp_falloff clear: the torque pushes the thing east,
            // toward the drop, ~2 map units/tic (the gear-0 impulse --
            // 130816 = FixedMul chain through finesine[2048] = 65535, the
            // table's truncated sine peak), and marks it falling + armed.
            reset_at_rest(8 * FRACUNIT);
            P_MobjThinker(mo_ptr);
            assert_eq!((*mo_ptr).momx, 130816, "mbf torque pushes toward the drop");
            assert_eq!((*mo_ptr).momy, 0, "mbf torque is perpendicular to the pivot");
            assert_eq!(
                mbf_intflags(mo_ptr) & MIF_FALLING,
                MIF_FALLING,
                "the torque marks the thing falling"
            );
            assert_eq!(mbf_intflags(mo_ptr) & MIF_ARMED, MIF_ARMED, "the at-rest arm arms the thing");
            assert_eq!(
                mbf_gear(mo_ptr),
                1,
                "the first falling pass steps the gear (mbf p_map.c:915-921)"
            );

            // Vanilla: the arm is skipped wholesale -- the vanilla thinker
            // shape, byte-identically (no momentum, no side state).
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            reset_at_rest(8 * FRACUNIT);
            P_MobjThinker(mo_ptr);
            assert_eq!((*mo_ptr).momx, 0, "vanilla keeps the thing resting");
            assert_eq!((*mo_ptr).momy, 0, "vanilla keeps the thing resting");

            // Boom: the comp bit exists only in the MBF comp vector -- the
            // Boom tier keeps the vanilla arm (the reference gates the
            // branch on `demo_version >= 203`).
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            reset_at_rest(8 * FRACUNIT);
            P_MobjThinker(mo_ptr);
            assert_eq!((*mo_ptr).momx, 0, "boom keeps the vanilla arm");

            // Mbf with comp_falloff = 1: the query is dead, the whole
            // at-rest arm is skipped, and the thing rests. The comp bits
            // latch at demo load, so this arm models a FRESH thing under
            // a comp_falloff latch -- re-attach its side-car record.
            set_live_complevel(Complevel::Mbf);

            let mut comp = [0u8; 32];

            comp[9] = 1; // comp_falloff
            latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp });
            mbf_detach_mobj(mo_ptr);
            mbf_attach_mobj(mo_ptr);
            mbf_set_dropoffz(mo_ptr, -64 * FRACUNIT);
            reset_at_rest(8 * FRACUNIT);
            P_MobjThinker(mo_ptr);
            assert_eq!((*mo_ptr).momx, 0, "comp_falloff = 1 restores the vanilla arm");
            assert_eq!(mbf_intflags(mo_ptr), 0, "no arm, no torque state at comp_falloff");

            // The drop-side selection from the other edge: the same thing
            // with its center on the SUPPORT side (dist > 0, support floor
            // at its z) takes the arm but no push -- the reference's
            // dropoff-direction conjunction -- leaving the falling bit
            // cleared and the gear reset.
            latch_mbf_demo_state(MbfDemoState::default());
            reset_at_rest(-8 * FRACUNIT);
            P_MobjThinker(mo_ptr);
            assert_eq!((*mo_ptr).momx, 0, "a supported center takes no torque");
            assert_eq!((*mo_ptr).momy, 0, "a supported center takes no torque");
            assert_eq!(mbf_intflags(mo_ptr) & MIF_ARMED, MIF_ARMED, "still armed at rest");
            assert_eq!(
                mbf_intflags(mo_ptr) & MIF_FALLING,
                0,
                "no momentum clears the falling mark"
            );
            assert_eq!(mbf_gear(mo_ptr), 0, "the torque reset zeroes the gear");

            // Cleanup: the side-car record goes, the engine statics and
            // the session defaults come back.
            mbf_init_thinkers();
            lines =        lines_before;
            blockmap =     bm_before;
            blockmaplump = bml_before;
            bmapwidth =    w_before;
            bmapheight =   h_before;
            bmaporgx =     orgx_before;
            bmaporgy =     orgy_before;
            validcount =   vc_before;
            tmthing =      tmthing_before;
            tmbbox =       tmbbox_before;
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// The T7a delta pin: one `check_position` call bumps the traversal
    /// counter exactly ONCE at Vanilla/Boom/Mbf (the byte-frozen stamp
    /// protocol -- the unchanged delta IS the lower-tier freeze proof)
    /// and exactly TWICE at Mbf21 (the top bump plus the dsda-gated
    /// re-raise before the lines sweep, dsda `p_map.c:1338-1343`). The
    /// empty 1x1 blockmap runs no callback, so the counter delta is the
    /// call's only observable state change.
    #[test]
    fn check_position_validcount_delta_follows_tier()
    {
        use std::ffi::c_short;

        use crate::doom::c_ffi::subsector_t;
        use crate::doom::p_setup::{
            bmapheight, bmaporgx, bmaporgy, bmapwidth, blocklinks, blockmap, blockmaplump,
            numnodes, subsectors
        };
        use crate::doom::r_main::validcount;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            // One blockmap cell that is empty for BOTH iterator flavors:
            // the offset points at the terminator, and the doubled -1
            // keeps the delimiter-skip arm (Boom/Mbf/Mbf21 advance one
            // entry before reading) on a terminator too -- vanilla reads
            // the first word, the higher tiers the second.
            let mut lump: [c_int; 2]                  = [-1, -1];
            let mut offsets: [c_int; 1]               = [0];
            let mut links: [*mut std::ffi::c_void; 1] = [std::ptr::null_mut()];

            // `numnodes == 0` degenerates R_PointInSubsector to
            // subsectors[0]; the leaf hands check_position its sector
            // heights.
            let mut sec: Box<sector_t> = Box::new(std::mem::zeroed());

            sec.floorheight =   0;
            sec.ceilingheight = 256 * FRACUNIT;

            let mut subsec_array: [subsector_t; 1] = [std::mem::zeroed()];

            subsec_array[0].sector = &mut *sec as *mut sector_t as *mut _;

            // The probed thing: no flags, so no MF_NOCLIP early-out --
            // the call crosses both sweeps (and at Mbf21 both bumps).
            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());
            let mo_ptr: *mut mobj_t = &mut *mo;

            (*mo_ptr).radius = 16 * FRACUNIT;
            (*mo_ptr).height = 56 * FRACUNIT;

            // Save/restore the engine statics the drive touches.
            let bm_before      = std::ptr::addr_of!(blockmap).
                read();
            let bml_before     = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before       = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before       = std::ptr::addr_of!(bmapheight).
                read();
            let orgx_before    = std::ptr::addr_of!(bmaporgx).
                read();
            let orgy_before    = std::ptr::addr_of!(bmaporgy).
                read();
            let bl_before      = std::ptr::addr_of!(blocklinks).
                read();
            let nn_before      = std::ptr::addr_of!(numnodes).
                read();
            let ss_before      = std::ptr::addr_of!(subsectors).
                read();
            let vc_before      = std::ptr::addr_of!(validcount).
                read();
            let tmthing_before = std::ptr::addr_of!(tmthing).
                read();
            let tmbbox_before  = tmbbox;

            blockmap =     offsets.as_mut_ptr();
            blockmaplump = lump.as_mut_ptr();
            bmapwidth =    1;
            bmapheight =   1;
            bmaporgx =     0;
            bmaporgy =     0;
            blocklinks =   links.as_mut_ptr();
            numnodes =     0;
            subsectors =   subsec_array.as_mut_ptr();

            let delta_at =
                |
                    expect: c_int
                | 
                {
                    validcount = 100;

                    let before = validcount;
                    let fits   = check_position(mo_ptr, 0, 0);

                    assert_eq!(fits, 1, "the empty cell fits");
                    assert_eq!(validcount - before, expect, "the validcount delta per call");
                };

            // Vanilla/Boom/Mbf: the single top-of-function bump -- the
            // byte-frozen stamp protocol, unchanged from today.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            delta_at(1);

            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            delta_at(1);

            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState::default());
            delta_at(1);

            // Mbf21: the top bump + the gated re-raise between the
            // sweeps -- the reference's per-call delta of two.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            delta_at(2);

            // Cleanup.
            blockmap =     bm_before;
            blockmaplump = bml_before;
            bmapwidth =    w_before;
            bmapheight =   h_before;
            bmaporgx =     orgx_before;
            bmaporgy =     orgy_before;
            blocklinks =   bl_before;
            numnodes =     nn_before;
            subsectors =   ss_before;
            validcount =   vc_before;
            tmthing =      tmthing_before;
            tmbbox =       tmbbox_before;
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// The arm's observable effect (the RIP-gate semantics,
    /// developer_spec.md:623-625): a line stamped during the things pass
    /// -- the state a nested line-stamping traversal leaves behind --
    /// is dedup-skipped by the lines sweep at Vanilla/Boom/Mbf, so
    /// `check_position` reports "fits" across a geometrically blocking
    /// wall; at Mbf21 the re-raise makes the stale stamp compare
    /// unequal and the line is reprocessed (blocked). The control run
    /// with a stale stamp blocks at every tier: the lower-tier skip is
    /// purely the counter dedup, byte-frozen from today.
    #[test]
    fn mbf21_validcount_reraise_reprocesses_lines_stamped_during_the_things_pass()
    {
        use std::ffi::c_short;

        use crate::doom::c_ffi::subsector_t;
        use crate::doom::p_setup::{
            bmapheight, bmaporgx, bmaporgy, bmapwidth, blocklinks, blockmap, blockmaplump, lines,
            numnodes, subsectors
        };
        use crate::doom::r_main::validcount;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe 
        {
            // A one-sided vertical line at x = 0 straddled by the probed
            // thing's bbox: `pit_check_line`'s one-sided arm blocks
            // unconditionally (tmunstuck is false for a non-player), so
            // a processed line turns the call into "blocked" and a
            // dedup-skipped one into "fits" -- the observable.
            let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
            let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

            v1.x =                0;
            v1.y =                -128 * FRACUNIT;
            v2.x =                0;
            v2.y =                128 * FRACUNIT;
            front.floorheight =   0;
            front.ceilingheight = 256 * FRACUNIT;

            let ld = &mut *line;

            ld.v1 =          &mut *v1;
            ld.v2 =          &mut *v2;
            ld.dx =          0;
            ld.dy =          256 * FRACUNIT;
            ld.slopetype =   1; // ST_VERTICAL
            ld.bbox =        
                [
                    128 * FRACUNIT,// TOP
                    -128 * FRACUNIT, // BOTTOM
                    0,// LEFT
                    0// RIGHT
                ];
            ld.frontsector = &mut *front as *mut sector_t as *mut _;
            ld.backsector =  std::ptr::null_mut();

            let mut lines_array: [line_t; 1] = [*ld];

            // One blockmap cell listing linedef 0: the leading delimiter
            // keeps both iterator flavors on the same single visit (the
            // falloff fixture's shape).
            let mut lump: [c_int; 3]                  = [0, 0, -1];
            let mut offsets: [c_int; 1]               = [0];
            let mut links: [*mut std::ffi::c_void; 1] = [std::ptr::null_mut()];
            let mut sec: Box<sector_t>                = Box::new(std::mem::zeroed());

            sec.floorheight =   0;
            sec.ceilingheight = 256 * FRACUNIT;

            let mut subsec_array: [subsector_t; 1] = [std::mem::zeroed()];

            subsec_array[0].sector = &mut *sec as *mut sector_t as *mut _;

            let mut mo: Box<mobj_t> = Box::new(std::mem::zeroed());
            let mo_ptr: *mut mobj_t = &mut *mo;

            (*mo_ptr).radius = 16 * FRACUNIT;
            (*mo_ptr).height = 56 * FRACUNIT;

            // Save/restore the engine statics the drive touches.
            let lines_before   = std::ptr::addr_of!(lines).
                read();
            let bm_before      = std::ptr::addr_of!(blockmap).
                read();
            let bml_before     = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before       = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before       = std::ptr::addr_of!(bmapheight).
                read();
            let orgx_before    = std::ptr::addr_of!(bmaporgx).
                read();
            let orgy_before    = std::ptr::addr_of!(bmaporgy).
                read();
            let bl_before      = std::ptr::addr_of!(blocklinks).
                read();
            let nn_before      = std::ptr::addr_of!(numnodes).
                read();
            let ss_before      = std::ptr::addr_of!(subsectors).
                read();
            let vc_before      = std::ptr::addr_of!(validcount).
                read();
            let tmthing_before = std::ptr::addr_of!(tmthing).
                read();
            let tmbbox_before  = tmbbox;

            lines =        lines_array.as_mut_ptr();
            blockmap =     offsets.as_mut_ptr();
            blockmaplump = lump.as_mut_ptr();
            bmapwidth =    1;
            bmapheight =   1;
            bmaporgx =     0;
            bmaporgy =     0;
            blocklinks =   links.as_mut_ptr();
            numnodes =     0;
            subsectors =   subsec_array.as_mut_ptr();

            let ld_ptr = lines_array.as_mut_ptr();

            // Control: a stale stamp (0) processes the line at every
            // tier -- the geometry blocks; the skip below is purely the
            // dedup compare.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            validcount =           42;
            (*ld_ptr).validcount = 0;
            assert_eq!(check_position(mo_ptr, 0, 0), 0, "vanilla processes a stale-stamped line");
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            validcount =           42;
            (*ld_ptr).validcount = 0;
            assert_eq!(check_position(mo_ptr, 0, 0), 0, "boom processes a stale-stamped line");
            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState::default());
            validcount =           42;
            (*ld_ptr).validcount = 0;
            assert_eq!(check_position(mo_ptr, 0, 0), 0, "mbf processes a stale-stamped line");
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            validcount =           42;
            (*ld_ptr).validcount = 0;
            assert_eq!(check_position(mo_ptr, 0, 0), 0, "mbf21 processes a stale-stamped line");

            // The nested-pass pre-stamp: the counter raised one past the
            // top bump with the line stamped at it -- exactly what a
            // nested check/iteration during the things sweep leaves.
            // Vanilla/Boom/Mbf: the lines sweep runs at the same value
            // and dedup-skips the wall ("fits"; the counter stays at the
            // nested value -- today's byte-frozen shape). Mbf21: the
            // re-raise moves the sweep past the nested stamps, the line
            // reprocesses ("blocked"), and the counter lands one higher
            // -- the reference's mbf21 delta.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            validcount =           42;
            (*ld_ptr).validcount = 43;
            assert_eq!(check_position(mo_ptr, 0, 0), 1, "vanilla skips the things-pass stamp");

            let vc_after = validcount;

            assert_eq!(vc_after, 43, "vanilla leaves the nested counter");
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            validcount =           42;
            (*ld_ptr).validcount = 43;
            assert_eq!(check_position(mo_ptr, 0, 0), 1, "boom skips the things-pass stamp");
            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState::default());
            validcount =           42;
            (*ld_ptr).validcount = 43;
            assert_eq!(check_position(mo_ptr, 0, 0), 1, "mbf skips the things-pass stamp");
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            validcount =           42;
            (*ld_ptr).validcount = 43;
            assert_eq!(
                check_position(mo_ptr, 0, 0),
                0,
                "mbf21 reprocesses the things-pass stamp"
            );

            let vc_after = validcount;

            assert_eq!(vc_after, 44, "mbf21 ends one increment higher");

            // Cleanup.
            lines =        lines_before;
            blockmap =     bm_before;
            blockmaplump = bml_before;
            bmapwidth =    w_before;
            bmapheight =   h_before;
            bmaporgx =     orgx_before;
            bmaporgy =     orgy_before;
            blocklinks =   bl_before;
            numnodes =     nn_before;
            subsectors =   ss_before;
            validcount =   vc_before;
            tmthing =      tmthing_before;
            tmbbox =       tmbbox_before;
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests (C3-T5: the projectile-group and ripper arms of pit_check_thing)
// ---------------------------------------------------------------------------
#[cfg(test)]
mod mbf21_t5_tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::{MF2_RIP, PG_GROUPLESS};

    use crate::doom::info::{MobjInfo, MT_TROOP};

    use crate::doom::m_random::{prndindex, rndindex};

    use crate::doom::p_enemy::mbf21::test_support::{boot_spawn_engine_once, mobj, place_subsector, World};

    use crate::doom::p_telept::mobj_t as TeleptMobjT;

    /// Arms `pit_check_thing`'s scratchpad for a missile sweep over
    /// `victim`: `tmthing` = the missile (MISSILE flag, target =
    /// `shooter`), coincident coordinates and nonzero radii so the
    /// blockdist gate passes.
    unsafe fn arm_missile_sweep(
        missile: *mut TeleptMobjT,
        shooter: *mut TeleptMobjT,
        victim: *mut TeleptMobjT
    )
    {
        (*missile).flags |= MF_MISSILE;
        (*missile).target =                            shooter;
        (*missile).radius =                            8 * FRACUNIT;
        (*victim).radius =                             8 * FRACUNIT;
        // The thrust divisor (P_DamageMobj divides by the victim's
        // info mass; the fabricated info is zeroed) and the missile
        // damage the roll multiplies.
        (*((*victim).info as *mut MobjInfo)).mass =    100;
        (*((*missile).info as *mut MobjInfo)).damage = 10;
        tmthing =                                      missile as *mut mobj_t;
        tmx =                                          (*victim).x;
        tmy =                                          (*victim).y;
        (*missile).x =                                 (*victim).x;
        (*missile).y =                                 (*victim).y;
        (*missile).z =                                 (*victim).z;
    }

    /// The projectile-group arm (dsda `p_map.c:686-703` +
    /// `:1046-1055`) against the vanilla species ladder: an unpatched
    /// same-species missile explodes without damage on BOTH sides
    /// (the seeded columns reproduce the vanilla ladder); a GROUPLESS
    /// author dissolves the immunity at the tier (the missile damages
    /// and explodes) while the same columns below the tier keep the
    /// vanilla no-damage explode.
    #[test]
    fn projectile_group_arm_replaces_the_species_ladder()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe 
        {
            let make_pair =
                |
                    world: &mut World
                | 
                {
                    let missile = mobj();

                    (*missile).mobjtype = MT_TROOP;

                    let shooter = mobj();

                    (*shooter).mobjtype = MT_TROOP;

                    let victim = mobj();

                    (*victim).mobjtype = MT_TROOP;
                    (*victim).flags =    MF_SHOOTABLE;
                    (*victim).health =   1000;
                    place_subsector(missile, world._subsector_box.as_mut_ptr());
                    (missile, shooter, victim)
                };

            // Unpatched: the species immunity explodes the missile
            // WITHOUT a damage roll (no pr_damage draw, health intact).
            let (missile, shooter, victim) = make_pair(&mut world);

            arm_missile_sweep(missile, shooter, victim);

            let rnd_before = rndindex;

            assert_eq!(pit_check_thing(victim as *mut mobj_t), 0, "the missile explodes");
            assert_eq!((*victim).health, 1000, "but deals no damage");

            let rnd_after = rndindex;

            assert_eq!(rnd_after, rnd_before, "no damage roll was drawn");

            // GROUPLESS: the immunity dissolves -- damage roll, health
            // drop, still an explode (return 0).
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].projectile_group = PG_GROUPLESS;

            let (missile, shooter, victim) = make_pair(&mut world);

            arm_missile_sweep(missile, shooter, victim);

            let rnd_before = rndindex;

            assert_eq!(pit_check_thing(victim as *mut mobj_t), 0, "the missile still explodes");
            assert!(
                (*victim).health < 1000,
                "but the groupless missile deals its damage (health {})",
                (*victim).health
            );

            // Two class draws: pr_damage for the roll, pr_painchance
            // inside P_DamageMobj (the fabricated painchance is 0, but
            // the reference draws before comparing).
            let rnd_after = rndindex;

            assert_eq!(rnd_after, rnd_before + 2, "the roll and pain draws ran");
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].projectile_group = 0;
        }

        // Freeze pin: the same GROUPLESS author below the tier keeps
        // the vanilla species ladder (explode, no damage, no roll).
        set_live_complevel(Complevel::Mbf);

        unsafe 
        {
            let missile = mobj();

            (*missile).mobjtype = MT_TROOP;

            let shooter = mobj();

            (*shooter).mobjtype = MT_TROOP;

            let victim = mobj();

            (*victim).mobjtype = MT_TROOP;
            (*victim).flags =    MF_SHOOTABLE;
            (*victim).health =   1000;
            place_subsector(missile, world._subsector_box.as_mut_ptr());
            arm_missile_sweep(missile, shooter, victim);
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].projectile_group = PG_GROUPLESS;

            let rnd_before = rndindex;

            assert_eq!(pit_check_thing(victim as *mut mobj_t), 0, "the vanilla explode");
            assert_eq!((*victim).health, 1000, "no damage below the tier");

            let rnd_after = rndindex;

            assert_eq!(rnd_after, rnd_before, "no roll below the tier");
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].projectile_group = 0;
        }

        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    /// The ripper pass-through (dsda `p_map.c:1081-1105`): an
    /// MF2_RIP-carrying missile rolls `((pr_mbf21 & 3) + 2) * damage`,
    /// bleeds the victim, damages, resets the guarded spechit store
    /// and FLIES ON (return 1 -- the no-explode behavior); the same
    /// word below the tier keeps the vanilla roll-and-explode
    /// (pr_damage, return 0, spechit store untouched). The rip sound
    /// column stays `Sfx::None` here: a sounding rip would walk the
    /// uninitialized audio listener path the house tests avoid (the
    /// column plumbing itself is the deh applier's tested surface).
    #[test]
    fn ripper_missiles_pass_through_their_victims()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe 
        {
            let missile = mobj();

            (*missile).mobjtype = MT_TROOP;
            (*missile).flags2 =   MF2_RIP;

            let shooter = mobj();

            (*shooter).mobjtype = MT_TROOP;

            // A CROSS-SPECIES victim: the projectile-immunity arm runs
            // ahead of the ripper pass-through in dsda too
            // (`p_map.c:1046` before `:1081`), so a same-species victim
            // would explode without damage even for a ripper.
            let victim = mobj();

            (*victim).mobjtype =                           crate::doom::info::MT_POSSESSED;
            (*victim).flags =                              MF_SHOOTABLE;
            (*victim).health =                             1000;
            (*((*missile).info as *mut MobjInfo)).damage = 10;
            place_subsector(missile, world._subsector_box.as_mut_ptr());
            arm_missile_sweep(missile, shooter, victim);
            numspechit = 5;

            // Prove the roll CLASS: the class seeds collapse onto
            // pr_all_in_one (no demo insurance), so after a reseed the
            // pit's FIRST class draw is exactly the probed value --
            // reseed, take one draw, reseed, and let the pit roll it.
            crate::doom::m_random::boom::reseed();

            let v = P_Random_class(PrClass::Mbf21);

            crate::doom::m_random::boom::reseed();

            let rnd_before = rndindex;
            let verdict    = pit_check_thing(victim as *mut mobj_t);

            assert_eq!(verdict, 1, "the ripper flies on (no explode)");
            assert_eq!(
                1000 - (*victim).health,
                ((v & 3) + 2) * 10,
                "the pr_mbf21 class decided the roll (v = {v})"
            );

            let spechit_after = numspechit;

            assert_eq!(spechit_after, 0, "the guarded spechit store reset");

            let _ = rnd_before; // the blood spawn's own draws are not pinned

            // The ordering pin (fix round 1): the projectile-immunity
            // arm runs BEFORE the ripper pass-through in dsda too
            // (`p_map.c:1046` before `:1081`), so a SAME-SPECIES
            // victim explodes without damage even for a ripper -- the
            // rip arm is never reached.
            let same = mobj();

            (*same).mobjtype = MT_TROOP;
            (*same).flags =    MF_SHOOTABLE;
            (*same).health =   1000;
            place_subsector(same, world._subsector_box.as_mut_ptr());
            arm_missile_sweep(missile, shooter, same);

            let rnd_before = rndindex;
            let verdict    = pit_check_thing(same as *mut mobj_t);

            assert_eq!(verdict, 0, "the same-species ripper still explodes");
            assert_eq!((*same).health, 1000, "but deals no damage");

            let rnd_after = rndindex;

            assert_eq!(rnd_after, rnd_before, "no roll was drawn (the immunity arm returned)");
        }

        // Freeze pin: the same word below the tier -- the vanilla
        // roll-and-explode (the vanilla cursor rolls, return 0, no
        // spechit reset).
        set_live_complevel(Complevel::Vanilla);

        unsafe 
        {
            let missile = mobj();

            (*missile).mobjtype = MT_TROOP;
            (*missile).flags2 =   MF2_RIP;

            let shooter = mobj();

            (*shooter).mobjtype = MT_TROOP;

            let victim = mobj();

            (*victim).mobjtype =                           crate::doom::info::MT_POSSESSED;
            (*victim).flags =                              MF_SHOOTABLE;
            (*victim).health =                             1000;
            (*((*missile).info as *mut MobjInfo)).damage = 10;
            place_subsector(missile, world._subsector_box.as_mut_ptr());
            arm_missile_sweep(missile, shooter, victim);
            numspechit = 5;

            // Prove the vanilla roll class the same way: probe the
            // cursor draw with the cursor restored (the rndtable walk
            // is pure cursor state), then let the pit roll it.
            let saved = prndindex;
            let r     = P_Random_class(PrClass::Damage);

            prndindex = saved;

            let prnd_before = prndindex;
            let verdict     = pit_check_thing(victim as *mut mobj_t);

            assert_eq!(verdict, 0, "the vanilla missile explodes");
            assert_eq!(
                1000 - (*victim).health,
                ((r % 8) + 1) * 10,
                "the vanilla pr_damage class decided the roll (r = {r})"
            );

            let spechit_after = numspechit;
            let prnd_after    = prndindex;

            assert_eq!(spechit_after, 5, "the spechit store untouched");

            let _ = (prnd_before, prnd_after); // the blood spawn's own draws are not pinned
        }
    }

    /// comp_ledgeblock (F3-C C3-T6; dsda `p_map.c:1605-1636`): ledges block
    /// ground enemies at mbf21 (the comp byte defaults 1 there), joining
    /// the dropoff clip as a dropoff-INDEPENDENT arm; scroll/pusher/puller
    /// movement (`MIF_SCROLLING`) suppresses it for the next xy move; and
    /// a small step (< 24) still proceeds. Drives `try_move_dropoff` over
    /// the falloff fixture's ledge (one vertical line, support floor 0
    /// west, pit floor -64 east): a destination straddling the lip reads
    /// `tmfloorz - tmdropoffz = 64`. The comp_dropoff arm carries the
    /// T7c3 `!dropoff` permit at mbf21 (dsda `p_map.c:1622-1628`: with
    /// the comp byte set and no ledgeblock, the clip takes only a move
    /// whose caller forbade dropping), while the MBF tier keeps the
    /// unconditional clip (the reference's e6y disjunct is live there).
    #[test]
    fn mbf21_ledge_block_blocks_ground_enemies_until_scrolled()
    {
        use std::ffi::c_short;

        use crate::doom::c_ffi::vertex_t;
        use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

        use crate::doom::compat::demo::{clear_boom_demo_state, latch_mbf_demo_state, MbfDemoState};
        use crate::doom::p_enemy::friends::{mbf_attach_mobj, mbf_init_thinkers, mbf_intflags, mbf_set_intflags};
        use crate::doom::p_mobj::consts::MIF_SCROLLING;
        use crate::doom::p_setup::{
            bmapheight, bmaporgx, bmaporgy, bmapwidth, blocklinks, blockmap, blockmaplump,
            numsubsectors, numsectors, subsectors, sectors
        };

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        mbf_init_thinkers();

        unsafe 
        {
            // The ledge geometry: the falloff fixture's line (support west,
            // pit east).
            let mut v1: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut v2: Box<vertex_t>    = Box::new(std::mem::zeroed());
            let mut front: Box<sector_t> = Box::new(std::mem::zeroed());
            let mut back: Box<sector_t>  = Box::new(std::mem::zeroed());
            let mut line: Box<line_t>    = Box::new(std::mem::zeroed());

            v1.x =                0;
            v1.y =                -128 * FRACUNIT;
            v2.x =                0;
            v2.y =                128 * FRACUNIT;
            front.floorheight =   -64 * FRACUNIT; // the pit (east, the line's front)
            front.ceilingheight = 256 * FRACUNIT;
            back.floorheight =    0; // the support platform (west)
            back.ceilingheight =  256 * FRACUNIT;

            let ld = &mut *line;

            ld.v1 =          &mut *v1;
            ld.v2 =          &mut *v2;
            ld.dx =          0;
            ld.dy =          256 * FRACUNIT;
            ld.slopetype =   1; // ST_VERTICAL
            ld.bbox =        
                [
                    128 * FRACUNIT,// TOP
                    -128 * FRACUNIT,// BOTTOM
                    0,// LEFT
                    0// RIGHT
                ];
            ld.frontsector = &mut *front as *mut sector_t as *mut _;
            ld.backsector =  &mut *back as *mut sector_t as *mut _;

            let mut lines_array: [line_t; 1] = [*ld];

            // One blockmap cell at (0, 0) listing linedef 0, plus the
            // 1-subsector world the success path's relink needs.
            let mut lump: [c_int; 3]                           = [0, 0, -1];
            let mut offsets: [c_int; 1]                        = [0];
            let mut sector_box: Box<[sector_t; 1]>             = Box::new(std::mem::zeroed::<[sector_t; 1]>());
            let mut sub_box: Box<[subsector_t; 1]>             = Box::new(std::mem::zeroed::<[subsector_t; 1]>());
            let mut links_box: Box<[*mut std::ffi::c_void; 1]> = Box::new(std::mem::zeroed::<[*mut std::ffi::c_void; 1]>());

            (*sub_box)[0].sector =        sector_box.as_mut_ptr() as *mut _;
            // The destination probe seeds tmfloorz/tmceilingz from the
            // destination subsector's sector: give it an open span (the
            // straddled line's opening then never lowers it).
            sector_box[0].floorheight =   0;
            sector_box[0].ceilingheight = 256 * FRACUNIT;

            let lines_before      = std::ptr::addr_of!(lines).
                read();
            let bm_before         = std::ptr::addr_of!(blockmap).
                read();
            let bml_before        = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before          = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before          = std::ptr::addr_of!(bmapheight).
                read();
            let orgx_before       = std::ptr::addr_of!(bmaporgx).
                read();
            let orgy_before       = std::ptr::addr_of!(bmaporgy).
                read();
            let sectors_before    = std::ptr::addr_of!(sectors).
                read();
            let numsectors_before = numsectors;
            let subs_before       = std::ptr::addr_of!(subsectors).
                read();
            let numsubs_before    = numsubsectors;
            let links_before      = std::ptr::addr_of!(blocklinks).
                read();

            lines =         lines_array.as_mut_ptr();
            blockmap =      offsets.as_mut_ptr();
            blockmaplump =  lump.as_mut_ptr();
            bmapwidth =     1;
            bmapheight =    1;
            bmaporgx =      0;
            bmaporgy =      0;
            sectors =       sector_box.as_mut_ptr();
            numsectors =    1;
            subsectors =    sub_box.as_mut_ptr();
            numsubsectors = 1;
            blocklinks =    links_box.as_mut_ptr();

            // The ground enemy: a plain shootable-class walker on the
            // support lip, moving east over the drop.
            let mut minfo: Box<crate::doom::info::MobjInfo> = Box::new(std::mem::zeroed());
            let mut mo: Box<mobj_t>                         = Box::new(std::mem::zeroed());
            let thing: *mut mobj_t                          = &mut *mo;

            (*thing).x =        0;
            (*thing).y =        0;
            (*thing).z =        0;
            (*thing).floorz =   0;
            (*thing).ceilingz = 256 * FRACUNIT;
            (*thing).radius =   16 * FRACUNIT;
            (*thing).height =   56 * FRACUNIT;
            (*thing).health =   100;
            // NOSECTOR|NOBLOCKMAP: the success path's relink stays a no-op
            // on the stack fixture (try_move never needs the links).
            (*thing).flags =    crate::doom::info::MF_COUNTKILL |
                crate::doom::info::MF_NOSECTOR |
                crate::doom::info::MF_NOBLOCKMAP;
            (*thing).tics =     -1;
            (*thing).info =     &mut *minfo as *mut crate::doom::info::MobjInfo as *mut _;

            let straddle     = 8 * FRACUNIT; // bbox straddles the lip line
            let pit_interior = 64 * FRACUNIT; // clear of the line: a small step
            let drive        = |
                dest_x: fixed_t,
                dropoff: c_int
            | -> c_int 
            {
                try_move_dropoff(thing, dest_x, 0, dropoff) as c_int
            };

            // Vanilla: the plain clip blocks the straddle (frozen).
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            assert_eq!(drive(straddle, 0), 0, "vanilla blocks the ledge straddle");

            // MBF, comp row all zero: the controlled ladder. dropoff = 1
            // (the dog-jump window is open) PROCEEDS; dropoff = 0 takes the
            // >24 clip. The side-car attach runs at the LIVE Mbf tier
            // (below it the attach no-ops -- mbf_friends gates it).
            set_live_complevel(Complevel::Mbf);
            latch_mbf_demo_state(MbfDemoState::default());
            mbf_attach_mobj(thing as *mut crate::doom::p_telept::mobj_t);
            assert_eq!(drive(straddle, 1), 1, "mbf: dropoff=1 proceeds over the drop");
            assert_eq!(drive(straddle, 0), 0, "mbf: dropoff=0 takes the >24 clip");

            // mbf21, the DEFAULT comp row (ledgeblock = 1): the ledge clip
            // is dropoff-INDEPENDENT -- dropoff=1 now blocks too.
            set_live_complevel(Complevel::Mbf21);

            let mut state = MbfDemoState::default();

            state.comp[28] = 1;
            latch_mbf_demo_state(state);
            assert_eq!(
                drive(straddle, 1),
                0,
                "mbf21: the ledge clip blocks the controlled move too"
            );
            assert_eq!(
                drive(pit_interior, 1),
                1,
                "a destination clear of the lip is a small step: proceeds"
            );

            // The scrolling disable arm: MIF_SCROLLING suppresses the clip
            // for the next xy move (set directly -- no setter exists on
            // this tree yet, the documented inert arm).
            mbf_set_intflags(
                thing as *mut crate::doom::p_telept::mobj_t,
                mbf_intflags(thing as *mut crate::doom::p_telept::mobj_t) | MIF_SCROLLING
            );
            assert_eq!(
                drive(straddle, 1),
                1,
                "the scrolling disable arm opens the clip for this move"
            );
            mbf_set_intflags(thing as *mut crate::doom::p_telept::mobj_t, 0);

            // The comp byte OFF restores the MBF world.
            let mut off = MbfDemoState::default();

            off.comp[28] = 0;
            latch_mbf_demo_state(off);
            assert_eq!(drive(straddle, 1), 1, "comp_ledgeblock = 0 restores the MBF arm");

            // T7c3, the `!dropoff` permit half of the comp_dropoff arm
            // (`p_map.c:1622-1628`): with comp_dropoff SET and the
            // ledgeblock byte clear, an mbf21 move whose caller ALLOWS
            // dropping proceeds over the >24 lip where the
            // unconditional clip blocked it, and the forbidding call
            // still clips. The Mbf tier keeps the unconditional clip
            // (the reference's e6y prboom_2 disjunct is live there --
            // `mbf <= prboom_2` in the reference enum).
            let mut permit = MbfDemoState::default();

            permit.comp[1] =  1; // comp_dropoff = 1: an explicit override of the default-0 byte
            permit.comp[28] = 0; // ledgeblock clear: the comp branch stands bare
            latch_mbf_demo_state(permit);
            set_live_complevel(Complevel::Mbf21);
            assert_eq!(
                drive(straddle, 1),
                1,
                "mbf21 comp_dropoff=1: a caller-permitted mover proceeds"
            );
            assert_eq!(
                drive(straddle, 0),
                0,
                "mbf21 comp_dropoff=1: a dropoff-forbidding move still clips"
            );
            set_live_complevel(Complevel::Mbf);
            assert_eq!(
                drive(straddle, 1),
                0,
                "mbf: the comp clip stays dropoff-independent (frozen)"
            );

            // Restore (leave no trace).
            lines = lines_before;
            std::ptr::addr_of_mut!(blockmap).
                write(bm_before);
            std::ptr::addr_of_mut!(blockmaplump).
                write(bml_before);
            std::ptr::addr_of_mut!(bmapwidth).
                write(w_before);
            std::ptr::addr_of_mut!(bmapheight).
                write(h_before);
            std::ptr::addr_of_mut!(bmaporgx).
                write(orgx_before);
            std::ptr::addr_of_mut!(bmaporgy).
                write(orgy_before);
            std::ptr::addr_of_mut!(sectors).
                write(sectors_before);
            numsectors = numsectors_before;
            std::ptr::addr_of_mut!(subsectors).
                write(subs_before);
            numsubsectors = numsubs_before;
            std::ptr::addr_of_mut!(blocklinks).
                write(links_before);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
